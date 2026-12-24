//! Word lists: do these letters make words, and which words could they become?

use std::sync::LazyLock;

/// One byte per letter: ASCII as it is, Thai moved to 0x80 and up.
fn code(c: char) -> Option<u8> {
    match c {
        ' '..='~' => Some(c as u8),
        '\u{0E01}'..='\u{0E5B}' => Some((c as u32 - 0x0E00 + 0x80) as u8),
        _ => None,
    }
}
pub fn letter(b: u8) -> char {
    if b < 0x80 { b as char } else { char::from_u32(b as u32 - 0x80 + 0x0E00).unwrap_or(' ') }
}

const NIKHAHIT: u8 = 0xCD;
const AA: u8 = 0xB2;
const AM: u8 = 0xB3;
fn tone(b: u8) -> bool {
    (0xC8..=0xCB).contains(&b)
}

/// Letters in the order the eye meets them: the ring of sara am sits below the tone mark.
/// `None` when the text holds something no word list knows.
pub fn seen(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let b = code(c)?;
        if b == AM {
            let at = if out.last().is_some_and(|x| tone(*x)) { out.len() - 1 } else { out.len() };
            out.insert(at, NIKHAHIT);
            out.push(AA);
        } else {
            out.push(b);
        }
    }
    Some(out)
}

/// Back to the spelling.
pub fn spelled(v: &[u8]) -> String {
    let mut out: Vec<u8> = vec![];
    for &b in v {
        let n = out.len();
        if b == AA && n > 0 && out[n - 1] == NIKHAHIT {
            out[n - 1] = AM;
        } else if b == AA && n > 1 && out[n - 2] == NIKHAHIT && tone(out[n - 1]) {
            out.remove(n - 2);
            out.push(AM);
        } else {
            out.push(b);
        }
    }
    out.into_iter().map(letter).collect()
}

/// Sorted words; a prefix is a range of them, so no tree is needed.
#[derive(Default)]
pub struct Dict {
    data: Vec<u8>,
    at: Vec<u32>,
    cost: Vec<u8>,
}

/// All words starting with the letters taken so far.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Prefix {
    lo: u32,
    hi: u32,
    len: u32,
}

impl Dict {
    pub fn new(words: impl Iterator<Item = (Vec<u8>, u8)>) -> Self {
        let mut v: Vec<_> = words.filter(|w| !w.0.is_empty()).collect();
        v.sort();
        v.dedup_by(|a, b| a.0 == b.0);
        let mut d = Self { at: vec![0], ..Self::default() };
        for (w, c) in v {
            d.data.extend(w);
            d.at.push(d.data.len() as u32);
            d.cost.push(c);
        }
        d
    }
    fn word(&self, i: u32) -> &[u8] {
        &self.data[self.at[i as usize] as usize..self.at[i as usize + 1] as usize]
    }
    pub fn start(&self) -> Prefix {
        Prefix { lo: 0, hi: self.cost.len() as u32, len: 0 }
    }
    pub fn step(&self, p: Prefix, b: u8) -> Option<Prefix> {
        let first = |ge: &dyn Fn(u8) -> bool| {
            let (mut a, mut z) = (p.lo, p.hi);
            while a < z {
                let m = (a + z) / 2;
                // A word that ends here sorts before all longer ones.
                if self.word(m).get(p.len as usize).is_some_and(|x| ge(*x)) { z = m } else { a = m + 1 }
            }
            a
        };
        let (lo, hi) = (first(&|x| x >= b), first(&|x| x > b));
        (lo < hi).then_some(Prefix { lo, hi, len: p.len + 1 })
    }
    /// Cost of the word that ends exactly here: minus the logarithm of its share of all text.
    pub fn ends(&self, p: Prefix) -> Option<f32> {
        (p.lo < p.hi && self.word(p.lo).len() == p.len as usize && p.len > 0).then(|| self.cost[p.lo as usize] as f32 / 10.0)
    }
}

pub static WORDS: LazyLock<Dict> = LazyLock::new(|| {
    let read = |z: &[u8]| {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(z), &mut s);
        s
    };
    let (th, en) = (read(include_bytes!("../assets/words/th.gz")), read(include_bytes!("../assets/words/en.gz")));
    Dict::new(th.lines().chain(en.lines()).filter_map(|l| {
        let (w, c) = l.split_once('\t')?;
        Some((seen(w)?, c.parse().ok()?))
    }))
});

/// Is this language?
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judged {
    /// Share of letters that belong to known words.
    pub known: f32,
    pub words: u32,
    /// Per letter; lower is more usual.
    pub cost: f32,
}

const UNKNOWN: f32 = 14.0;

pub fn judge(s: &str, own: &Dict) -> Judged {
    let Some(v) = seen(s) else { return Judged { known: 0.0, words: 0, cost: UNKNOWN } };
    let low: Vec<u8> = v.iter().map(u8::to_ascii_lowercase).collect();
    let n = v.len();
    let latin = |b: u8| b.is_ascii_alphabetic();
    // Best way to cut the line into words: cost, unknown letters, words.
    let mut best = vec![(f32::MAX, 0u32, 0u32); n + 1];
    best[0] = (0.0, 0, 0);
    for i in 0..n {
        let (c, u, w) = best[i];
        if c == f32::MAX {
            continue;
        }
        let mut offer = |j: usize, x: (f32, u32, u32)| {
            if x.0 < best[j].0 {
                best[j] = x;
            }
        };
        let b = v[i];
        // Digits and signs stand for themselves; so do the repeat and shortening marks.
        let free = !(latin(b) || b >= 0x80) || matches!(b, 0xC6 | 0xAF) || (0xD0..=0xD9).contains(&b);
        offer(i + 1, if free { (c + 0.5, u, w) } else { (c + UNKNOWN, u + 1, w) });
        if latin(b) && i > 0 && latin(v[i - 1]) {
            continue; // Latin words are not run together
        }
        for d in [&*WORDS, own] {
            let mut p = d.start();
            for j in i..n {
                let Some(q) = d.step(p, low[j]) else { break };
                p = q;
                if let Some(k) = d.ends(p)
                    && !(latin(low[j]) && j + 1 < n && latin(low[j + 1]))
                {
                    offer(j + 1, (c + k, u, w + 1));
                }
            }
        }
        // Short capitals are names of things: DNA, CPU.
        let caps = v[i..].iter().take_while(|b| b.is_ascii_uppercase()).count();
        if (2..=5).contains(&caps) && !v.get(i + caps).is_some_and(|b| latin(*b)) {
            offer(i + caps, (c + 10.0, u, w + 1));
        }
    }
    let letters = v.iter().filter(|b| latin(**b) || **b >= 0x80).count().max(1) as f32;
    let (c, u, w) = best[n];
    Judged { known: 1.0 - u as f32 / letters, words: w, cost: c / letters }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_survives() {
        for s in ["น้ำ", "คำ", "การบ้าน", "กำลัง", "Hello 25"] {
            assert_eq!(spelled(&seen(s).unwrap()), s);
        }
    }

    #[test]
    fn knows_words_from_noise() {
        let own = Dict::default();
        for s in ["การบ้านวันศุกร์", "ความเร่งเข้าสู่ศูนย์กลาง", "แรงลัพธ์เท่ากับศูนย์", "น้ำหนักและมวล", "Newton second law", "homework for Monday", "ประเทศไทย 2569", "ต่าง ๆ", "DNA", "ใช้น้ำ 2 แก้ว"] {
            assert!(judge(s, &own).known > 0.99, "{s} {:?}", judge(s, &own));
        }
        for s in ["แรงฉันท์เท่ากับมวลดูฌความเร่ง", "โดธจสฮัางข้อมูล", "asปkjhq", "ใบใม้งสีเขียอ", "น้ำหนัถและฉมอล", "emeษgy", "ก", "กขค", "Data sสาwcture"] {
            assert!(judge(s, &own).known < 0.99, "{s} {:?}", judge(s, &own));
        }
        let own = Dict::new([(seen("ศิรัช").unwrap(), 80)].into_iter());
        assert!(judge("ศิรัช", &own).known == 1.0 && judge("ศิรัช", &Dict::default()).known < 1.0);
    }

    #[test]
    #[ignore]
    fn costs() {
        let own = Dict::default();
        let good = ["เราไปโรงเรียนทุกวัน", "ฝนตกหนักมาก", "ต้นไม้ใหญ่", "ส่งงานพรุ่งนี้", "น้ำแข็งละลาย", "ประวัติศาสตร์ไทย", "สมการเชิงเส้น", "โครงสร้างข้อมูล", "เซลล์พืชและสัตว์", "ปฏิกิริยาเคมี", "การเคลื่อนที่แบบวงกลม", "พาราโบลาหงาย", "จุดตัดแกน", "กราฟเส้นตรง", "good morning", "chemistry", "ความเร่ง", "แรง", "งาน"];
        let bad = ["ส่งงาบนชุบนี้", "สมการเขิงเส้น", "น้ำหนักปละมาก", "กองทัพบกนักณนาค", "ฝมตกหนักมาก", "ฟมตกหนักมาก", "พิชิตตอนจบของ", "กองทัพบกพัวพันยม", "น้ำหนักณมวล", "กองพลหพิกมายาภ"];
        for (t, v) in [("good", &good[..]), ("bad", &bad[..])] {
            for s in v {
                println!("{t} {s} {:?}", judge(s, &own));
            }
        }
    }
}
