//! X11 pen pressure through XInput2.
//!
//! Position and clicks already reach the app as ordinary pointer events. We open
//! a second connection and listen to raw events only for pressure and tool type.

use super::PenHub;
use std::collections::HashMap;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xinput::{self, ConnectionExt as _, DeviceClassData, XIEventMask},
        xproto::ConnectionExt as _,
    },
};

struct Dev {
    axis: u16,
    min: f32,
    max: f32,
    eraser: bool,
}

pub fn spawn(hub: PenHub, _window: u32) {
    let _ = std::thread::Builder::new().name("pen-x11".into()).spawn(move || {
        if let Err(e) = run(hub) {
            log::warn!("x11 pen backend stopped: {e}");
        }
    });
}

fn fp(v: xinput::Fp3232) -> f32 {
    v.integral as f32 + v.frac as f32 / 4_294_967_296.0
}

fn scan(c: &impl Connection, hub: &PenHub, pressure_atom: u32) -> Result<HashMap<u16, Dev>, Box<dyn std::error::Error>> {
    let mut devs = HashMap::new();
    let mut names = Vec::new();
    for info in c.xinput_xi_query_device(xinput::Device::ALL)?.reply()?.infos {
        // Slave devices only; masters mirror whichever slave moved last.
        if !matches!(info.type_, xinput::DeviceType::SLAVE_POINTER | xinput::DeviceType::FLOATING_SLAVE) {
            continue;
        }
        let name = String::from_utf8_lossy(&info.name).into_owned();
        for class in &info.classes {
            if let DeviceClassData::Valuator(v) = &class.data
                && v.label == pressure_atom
            {
                devs.insert(info.deviceid, Dev {
                    axis: v.number,
                    min: fp(v.min),
                    max: fp(v.max),
                    eraser: name.to_lowercase().contains("eraser"),
                });
                names.push(name.clone());
            }
        }
    }
    hub.with(|s| s.devices = names);
    Ok(devs)
}

fn run(hub: PenHub) -> Result<(), Box<dyn std::error::Error>> {
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    c.xinput_xi_query_version(2, 2)?.reply()?;
    let atom = c.intern_atom(false, b"Abs Pressure")?.reply()?.atom;
    c.xinput_xi_select_events(root, &[
        xinput::EventMask {
            deviceid: xinput::Device::ALL_MASTER.into(),
            mask: vec![XIEventMask::RAW_MOTION | XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE],
        },
        xinput::EventMask { deviceid: xinput::Device::ALL.into(), mask: vec![XIEventMask::HIERARCHY] },
    ])?;
    c.flush()?;
    let mut devs = scan(&c, &hub, atom)?;
    hub.with(|s| s.backend = "X11 XInput2");
    loop {
        match c.wait_for_event()? {
            Event::XinputRawMotion(e) | Event::XinputRawButtonPress(e) => {
                let Some(d) = devs.get(&e.sourceid) else {
                    hub.with(|s| s.ambient_pressure = None);
                    continue;
                };
                // axisvalues is packed: one entry per set bit in the mask.
                let mut idx = 0;
                for (word, bits) in e.valuator_mask.iter().enumerate() {
                    for b in 0..32u16 {
                        if bits & (1 << b) != 0 {
                            if word as u16 * 32 + b == d.axis
                                && let Some(v) = e.axisvalues.get(idx)
                            {
                                let p = ((fp(*v) - d.min) / (d.max - d.min).max(1.0)).clamp(0.0, 1.0);
                                hub.with(|s| {
                                    s.ambient_pressure = Some(p);
                                    s.ambient_eraser = d.eraser;
                                });
                            }
                            idx += 1;
                        }
                    }
                }
            }
            Event::XinputHierarchy(_) => devs = scan(&c, &hub, atom)?,
            _ => {}
        }
    }
}
