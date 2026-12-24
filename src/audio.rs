//! Lecture recording and playback. Mono 16 kHz µ-law WAV: about 1 MB a minute and
//! playable by any other program.

use cpal::{
    BufferSize, SampleFormat, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, AtomicUsize, Ordering},
};

const RATE: u32 = 16_000;

fn encode(v: f32) -> u8 {
    let s = (v.clamp(-1.0, 1.0) * 32767.0) as i32;
    let sign = if s < 0 { 0x80 } else { 0 };
    let m = (s.abs() + 132).min(32767);
    let exp = (31 - m.leading_zeros() as i32 - 7).clamp(0, 7);
    !(sign | (exp << 4) as u8 | ((m >> (exp + 3)) & 0xf) as u8)
}

fn decode(b: u8) -> f32 {
    let b = !b;
    let exp = ((b >> 4) & 7) as i32;
    let m = ((((b & 0xf) as i32) << 3) + 132) << exp;
    let v = (m - 132) as f32 / 32768.0;
    if b & 0x80 != 0 { -v } else { v }
}

pub fn wav(data: &[u8]) -> Vec<u8> {
    let n = data.len() as u32;
    let mut w = Vec::with_capacity(data.len() + 58);
    w.extend(b"RIFF");
    w.extend((50 + n).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(18u32.to_le_bytes());
    w.extend(7u16.to_le_bytes()); // µ-law
    w.extend(1u16.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(8u16.to_le_bytes());
    w.extend(0u16.to_le_bytes());
    w.extend(b"fact");
    w.extend(4u32.to_le_bytes());
    w.extend(n.to_le_bytes());
    w.extend(b"data");
    w.extend(n.to_le_bytes());
    w.extend(data);
    w
}

fn samples(wav: &[u8]) -> &[u8] {
    wav.windows(4).take(200).position(|w| w == b"data").and_then(|i| wav.get(i + 8..)).unwrap_or(&[])
}

pub struct Recorder {
    _stream: Stream,
    buf: Arc<Mutex<Vec<u8>>>,
    level: Arc<AtomicU32>,
    pub started: i64,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Recorder {
    pub fn start() -> Result<Self, String> {
        let dev = cpal::default_host().default_input_device().ok_or("no microphone")?;
        let sup = dev.default_input_config().map_err(err)?;
        let (rate, ch) = (sup.sample_rate(), sup.channels() as usize);
        let cfg = StreamConfig { channels: sup.channels(), sample_rate: rate, buffer_size: BufferSize::Default };
        let buf: Arc<Mutex<Vec<u8>>> = Arc::default();
        let level = Arc::new(AtomicU32::new(0));
        let mut push = {
            let (buf, level) = (buf.clone(), level.clone());
            let step = RATE as f64 / rate as f64;
            // Average input samples into each output sample: a cheap low-pass filter.
            let (mut phase, mut acc, mut n) = (0.0f64, 0.0f32, 0.0f32);
            move |frame: f32| {
                acc += frame;
                n += 1.0;
                phase += step;
                while phase >= 1.0 {
                    phase -= 1.0;
                    let v = if n > 0.0 { acc / n } else { 0.0 };
                    let old = f32::from_bits(level.load(Ordering::Relaxed));
                    level.store((v.abs()).max(old * 0.9995).to_bits(), Ordering::Relaxed);
                    crate::render::lock(&buf).push(encode(v));
                    (acc, n) = (0.0, 0.0);
                }
            }
        };
        let bad = |e| log::warn!("recording: {e}");
        let st = match sup.sample_format() {
            SampleFormat::F32 => dev.build_input_stream(cfg, move |d: &[f32], _| d.chunks(ch).for_each(|f| push(f.iter().sum::<f32>() / ch as f32)), bad, None),
            SampleFormat::I16 => dev.build_input_stream(cfg, move |d: &[i16], _| d.chunks(ch).for_each(|f| push(f.iter().map(|v| *v as f32 / 32768.0).sum::<f32>() / ch as f32)), bad, None),
            SampleFormat::I32 => dev.build_input_stream(cfg, move |d: &[i32], _| d.chunks(ch).for_each(|f| push(f.iter().map(|v| *v as f32 / 2_147_483_648.0).sum::<f32>() / ch as f32)), bad, None),
            f => return Err(format!("unsupported microphone format {f:?}")),
        }
        .map_err(err)?;
        st.play().map_err(err)?;
        Ok(Self { _stream: st, buf, level, started: crate::model::now_ms() })
    }
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
    pub fn ms(&self) -> u64 {
        crate::render::lock(&self.buf).len() as u64 * 1000 / RATE as u64
    }
    pub fn finish(self) -> (Vec<u8>, u64) {
        let ms = self.ms();
        let w = wav(&crate::render::lock(&self.buf));
        (w, ms)
    }
}

pub struct Player {
    stream: Stream,
    pos: Arc<AtomicUsize>,
    len: usize,
    pub playing: bool,
    pub started: i64,
    pub asset: String,
}

impl Player {
    pub fn open(file: &[u8], started: i64, asset: String) -> Result<Self, String> {
        let data: Arc<[u8]> = samples(file).into();
        let len = data.len();
        let dev = cpal::default_host().default_output_device().ok_or("no speaker")?;
        let sup = dev.default_output_config().map_err(err)?;
        let (rate, ch) = (sup.sample_rate(), sup.channels() as usize);
        let cfg = StreamConfig { channels: sup.channels(), sample_rate: rate, buffer_size: BufferSize::Default };
        let pos = Arc::new(AtomicUsize::new(0));
        let p = pos.clone();
        let mut frac = 0.0f64;
        let mut next = move || {
            let i = p.load(Ordering::Relaxed);
            let g = |i: usize| data.get(i).map_or(0.0, |b| decode(*b));
            let v = g(i) + (g(i + 1) - g(i)) * frac as f32;
            frac += RATE as f64 / rate as f64;
            let whole = frac as usize;
            frac -= whole as f64;
            if whole > 0 {
                p.store((i + whole).min(data.len()), Ordering::Relaxed);
            }
            v
        };
        let bad = |e| log::warn!("playback: {e}");
        let stream = match sup.sample_format() {
            SampleFormat::F32 => dev.build_output_stream(cfg, move |d: &mut [f32], _| d.chunks_mut(ch).for_each(|f| f.fill(next())), bad, None),
            SampleFormat::I16 => dev.build_output_stream(cfg, move |d: &mut [i16], _| d.chunks_mut(ch).for_each(|f| f.fill((next() * 32767.0) as i16)), bad, None),
            SampleFormat::I32 => dev.build_output_stream(cfg, move |d: &mut [i32], _| d.chunks_mut(ch).for_each(|f| f.fill((next() * 2_147_483_000.0) as i32)), bad, None),
            f => return Err(format!("unsupported speaker format {f:?}")),
        }
        .map_err(err)?;
        stream.play().map_err(err)?;
        Ok(Self { stream, pos, len, playing: true, started, asset })
    }
    pub fn ms(&self) -> u64 {
        self.pos.load(Ordering::Relaxed) as u64 * 1000 / RATE as u64
    }
    pub fn total(&self) -> u64 {
        self.len as u64 * 1000 / RATE as u64
    }
    pub fn seek(&self, ms: u64) {
        self.pos.store(((ms * RATE as u64 / 1000) as usize).min(self.len), Ordering::Relaxed);
    }
    pub fn toggle(&mut self) {
        self.playing = !self.playing;
        let _ = if self.playing { self.stream.play() } else { self.stream.pause() };
    }
    pub fn done(&self) -> bool {
        self.pos.load(Ordering::Relaxed) >= self.len
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mulaw_round_trip() {
        for v in [-0.9f32, -0.1, 0.0, 0.003, 0.25, 0.99] {
            assert!((decode(encode(v)) - v).abs() < 0.03, "{v} -> {}", decode(encode(v)));
        }
        assert_eq!(samples(&wav(&[1, 2, 3])), &[1, 2, 3]);
    }
}
