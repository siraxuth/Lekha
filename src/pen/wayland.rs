//! Wayland `tablet-v2` client that shares winit's connection.
//!
//! Compositors only deliver tablet events to the client that owns the focused
//! surface, so a second connection would never hear anything. We wrap the same
//! `wl_display` and read from a private event queue on our own thread.

use super::{PenEvent, PenHub, PenSample};
use std::collections::HashMap;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat},
};
use wayland_protocols::wp::{
    cursor_shape::v1::client::{
        wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
        wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
    },
    tablet::zv2::client::{
        zwp_tablet_manager_v2::ZwpTabletManagerV2,
        zwp_tablet_pad_group_v2::{self, ZwpTabletPadGroupV2},
        zwp_tablet_pad_ring_v2::ZwpTabletPadRingV2,
        zwp_tablet_pad_strip_v2::ZwpTabletPadStripV2,
        zwp_tablet_pad_v2::{self, ZwpTabletPadV2},
        zwp_tablet_seat_v2::{self, ZwpTabletSeatV2},
        zwp_tablet_tool_v2::{self, ZwpTabletToolV2},
        zwp_tablet_v2::{self, ZwpTabletV2},
    },
};

const BTN_STYLUS: u32 = 0x14b;
const BTN_STYLUS2: u32 = 0x14c;

struct Tool {
    cur: PenSample,
    has_pressure: bool,
    dirty: bool,
    left: bool,
    cursor: Option<WpCursorShapeDeviceV1>,
}

struct State {
    hub: PenHub,
    tools: HashMap<ObjectId, Tool>,
    tablets: HashMap<ObjectId, String>,
    cursor_mgr: Option<WpCursorShapeManagerV1>,
}

pub fn spawn(hub: PenHub, display: *mut std::ffi::c_void) {
    let addr = display as usize;
    let r = std::thread::Builder::new().name("pen-wayland".into()).spawn(move || {
        // SAFETY: winit keeps the display alive for the life of the process; the
        // app leaves through `process::exit`, so this thread never outlives it.
        let backend = unsafe { Backend::from_foreign_display((addr as *mut std::ffi::c_void).cast()) };
        if let Err(e) = run(hub, Connection::from_backend(backend)) {
            log::warn!("wayland pen backend stopped: {e}");
        }
    });
    if let Err(e) = r {
        log::warn!("cannot start pen thread: {e}");
    }
}

fn run(hub: PenHub, conn: Connection) -> Result<(), Box<dyn std::error::Error>> {
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let mgr: ZwpTabletManagerV2 = globals.bind(&qh, 1..=1, ())?;
    let cursor_mgr = globals.bind(&qh, 1..=1, ()).ok();
    let seats: Vec<(u32, u32)> = globals.contents().with_list(|l| {
        l.iter()
            .filter(|g| g.interface == "wl_seat")
            .map(|g| (g.name, g.version))
            .collect()
    });
    for (name, version) in seats {
        let seat: wl_seat::WlSeat = globals.registry().bind(name, version.min(5), &qh, ());
        mgr.get_tablet_seat(&seat, &qh, ());
    }
    hub.with(|s| s.backend = "Wayland tablet-v2");
    let mut state = State { hub, tools: HashMap::new(), tablets: HashMap::new(), cursor_mgr };
    loop {
        queue.blocking_dispatch(&mut state)?;
    }
}

impl State {
    fn publish_devices(&self) {
        let mut names: Vec<_> = self.tablets.values().filter(|n| !n.is_empty()).cloned().collect();
        names.sort();
        names.dedup();
        self.hub.with(|s| s.devices = names);
    }
}

impl Dispatch<ZwpTabletSeatV2, ()> for State {
    fn event(s: &mut Self, _: &ZwpTabletSeatV2, ev: zwp_tablet_seat_v2::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match ev {
            zwp_tablet_seat_v2::Event::ToolAdded { id } => {
                let cursor = s.cursor_mgr.as_ref().map(|m| m.get_tablet_tool_v2(&id, qh, ()));
                s.tools.insert(id.id(), Tool {
                    cur: PenSample { pos: [0.0; 2], pressure: 0.0, tilt: [0.0; 2], down: false, eraser: false, buttons: 0, time_ms: 0 },
                    has_pressure: false,
                    dirty: false,
                    left: false,
                    cursor,
                });
            }
            zwp_tablet_seat_v2::Event::TabletAdded { id } => {
                s.tablets.insert(id.id(), String::new());
            }
            _ => {}
        }
    }
    event_created_child!(State, ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (ZwpTabletToolV2, ()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (ZwpTabletPadV2, ()),
    ]);
}

impl Dispatch<ZwpTabletV2, ()> for State {
    fn event(s: &mut Self, t: &ZwpTabletV2, ev: zwp_tablet_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            zwp_tablet_v2::Event::Name { name } => {
                s.tablets.insert(t.id(), name);
            }
            zwp_tablet_v2::Event::Done => s.publish_devices(),
            zwp_tablet_v2::Event::Removed => {
                s.tablets.remove(&t.id());
                s.publish_devices();
                t.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpTabletToolV2, ()> for State {
    fn event(s: &mut Self, obj: &ZwpTabletToolV2, ev: zwp_tablet_tool_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwp_tablet_tool_v2::{ButtonState, Capability, Event as E, Type};
        let Some(t) = s.tools.get_mut(&obj.id()) else { return };
        match ev {
            E::Type { tool_type: WEnum::Value(ty) } => t.cur.eraser = ty == Type::Eraser,
            E::Capability { capability: WEnum::Value(Capability::Pressure) } => t.has_pressure = true,
            E::ProximityIn { serial, .. } => {
                t.left = false;
                if let Some(c) = &t.cursor {
                    c.set_shape(serial, Shape::Crosshair);
                }
            }
            E::ProximityOut => {
                t.left = true;
                t.dirty = true;
            }
            E::Down { .. } => {
                t.cur.down = true;
                t.dirty = true;
            }
            E::Up => {
                t.cur.down = false;
                t.dirty = true;
            }
            E::Motion { x, y } => {
                t.cur.pos = [x as f32, y as f32];
                t.dirty = true;
            }
            E::Pressure { pressure } => {
                t.cur.pressure = pressure as f32 / 65535.0;
                t.dirty = true;
            }
            E::Tilt { tilt_x, tilt_y } => t.cur.tilt = [tilt_x as f32, tilt_y as f32],
            E::Button { button, state, .. } => {
                let bit = match button {
                    BTN_STYLUS => 1,
                    BTN_STYLUS2 => 2,
                    _ => 0,
                };
                if state == WEnum::Value(ButtonState::Pressed) {
                    t.cur.buttons |= bit;
                } else {
                    t.cur.buttons &= !bit;
                }
                t.dirty = true;
            }
            E::Frame { time } => {
                if !std::mem::take(&mut t.dirty) {
                    return;
                }
                t.cur.time_ms = time;
                let mut out = t.cur;
                if !t.has_pressure {
                    out.pressure = 0.5;
                }
                if t.left {
                    // Some drivers drop proximity without sending `up` first.
                    if out.down {
                        out.down = false;
                        t.cur.down = false;
                        s.hub.push(PenEvent::Sample(out));
                    }
                    t.cur.buttons = 0;
                    s.hub.push(PenEvent::Leave);
                } else {
                    s.hub.push(PenEvent::Sample(out));
                }
            }
            E::Removed => {
                if let Some(t) = s.tools.remove(&obj.id()) {
                    if let Some(c) = t.cursor {
                        c.destroy();
                    }
                    s.hub.push(PenEvent::Leave);
                }
                obj.destroy();
            }
            _ => {}
        }
    }
}

// Pads (express keys) are normally mapped to shortcuts by the driver or compositor.
// We only need to accept the objects they announce.
impl Dispatch<ZwpTabletPadV2, ()> for State {
    fn event(_: &mut Self, _: &ZwpTabletPadV2, _: zwp_tablet_pad_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    event_created_child!(State, ZwpTabletPadV2, [
        zwp_tablet_pad_v2::EVT_GROUP_OPCODE => (ZwpTabletPadGroupV2, ()),
    ]);
}
impl Dispatch<ZwpTabletPadGroupV2, ()> for State {
    fn event(_: &mut Self, _: &ZwpTabletPadGroupV2, _: zwp_tablet_pad_group_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    event_created_child!(State, ZwpTabletPadGroupV2, [
        zwp_tablet_pad_group_v2::EVT_RING_OPCODE => (ZwpTabletPadRingV2, ()),
        zwp_tablet_pad_group_v2::EVT_STRIP_OPCODE => (ZwpTabletPadStripV2, ()),
    ]);
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

macro_rules! ignore_events {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore_events!(wl_seat::WlSeat, ZwpTabletManagerV2, ZwpTabletPadRingV2, ZwpTabletPadStripV2, WpCursorShapeManagerV1, WpCursorShapeDeviceV1);

#[cfg(test)]
mod tests {
    //! A tiny in-process compositor sends real protocol messages to the backend.
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use wayland_client::protocol::{wl_compositor as cc, wl_surface as cs};
    use wayland_protocols::wp::tablet::zv2::server as srv;
    use wayland_server::{
        Client, DataInit, Dispatch as SDispatch, Display, DisplayHandle, GlobalDispatch, New, Resource,
        protocol::{wl_compositor, wl_region, wl_seat, wl_surface},
    };

    #[derive(Default)]
    struct Srv {
        surface: Option<wl_surface::WlSurface>,
        seat: Option<srv::zwp_tablet_seat_v2::ZwpTabletSeatV2>,
    }
    macro_rules! global {
        ($($t:ty),*) => {$(impl GlobalDispatch<$t, ()> for Srv {
            fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, r: New<$t>, _: &(), d: &mut DataInit<'_, Self>) {
                d.init(r, ());
            }
        })*};
    }
    global!(wl_seat::WlSeat, wl_compositor::WlCompositor, srv::zwp_tablet_manager_v2::ZwpTabletManagerV2);
    macro_rules! quiet {
        ($($t:ty),*) => {$(impl SDispatch<$t, ()> for Srv {
            fn request(_: &mut Self, _: &Client, _: &$t, _: <$t as Resource>::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
        })*};
    }
    quiet!(wl_seat::WlSeat, wl_surface::WlSurface, wl_region::WlRegion, srv::zwp_tablet_seat_v2::ZwpTabletSeatV2, srv::zwp_tablet_v2::ZwpTabletV2, srv::zwp_tablet_tool_v2::ZwpTabletToolV2);
    impl SDispatch<wl_compositor::WlCompositor, ()> for Srv {
        fn request(s: &mut Self, _: &Client, _: &wl_compositor::WlCompositor, r: wl_compositor::Request, _: &(), _: &DisplayHandle, d: &mut DataInit<'_, Self>) {
            if let wl_compositor::Request::CreateSurface { id } = r {
                s.surface = Some(d.init(id, ()));
            }
        }
    }
    impl SDispatch<srv::zwp_tablet_manager_v2::ZwpTabletManagerV2, ()> for Srv {
        fn request(s: &mut Self, _: &Client, _: &srv::zwp_tablet_manager_v2::ZwpTabletManagerV2, r: srv::zwp_tablet_manager_v2::Request, _: &(), _: &DisplayHandle, d: &mut DataInit<'_, Self>) {
            if let srv::zwp_tablet_manager_v2::Request::GetTabletSeat { tablet_seat, .. } = r {
                s.seat = Some(d.init(tablet_seat, ()));
            }
        }
    }

    /// Stands in for winit: owns the surface on its own queue of the same connection.
    struct Win;
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Win {
        fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<cc::WlCompositor, ()> for Win {
        fn event(_: &mut Self, _: &cc::WlCompositor, _: cc::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<cs::WlSurface, ()> for Win {
        fn event(_: &mut Self, _: &cs::WlSurface, _: cs::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    #[test]
    fn a_stroke_arrives_with_pressure_buttons_and_eraser() {
        use srv::zwp_tablet_tool_v2::{ButtonState, Capability, Type};
        let (a, b) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut disp: Display<Srv> = Display::new().unwrap();
            let mut dh = disp.handle();
            dh.create_global::<Srv, wl_seat::WlSeat, _>(5, ());
            dh.create_global::<Srv, wl_compositor::WlCompositor, _>(4, ());
            dh.create_global::<Srv, srv::zwp_tablet_manager_v2::ZwpTabletManagerV2, _>(1, ());
            let client = dh.insert_client(b, Arc::new(())).unwrap();
            let mut s = Srv::default();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while s.seat.is_none() || s.surface.is_none() {
                assert!(std::time::Instant::now() < until, "client never asked for the tablet");
                disp.dispatch_clients(&mut s).unwrap();
                disp.flush_clients().unwrap();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let (seat, surf) = (s.seat.clone().unwrap(), s.surface.clone().unwrap());
            let tab = client.create_resource::<srv::zwp_tablet_v2::ZwpTabletV2, _, Srv>(&dh, 1, ()).unwrap();
            seat.tablet_added(&tab);
            tab.name("VEIKK Test Pen".into());
            tab.done();
            for ty in [Type::Pen, Type::Eraser] {
                let t = client.create_resource::<srv::zwp_tablet_tool_v2::ZwpTabletToolV2, _, Srv>(&dh, 1, ()).unwrap();
                seat.tool_added(&t);
                t._type(ty);
                t.capability(Capability::Pressure);
                t.done();
                t.proximity_in(1, &tab, &surf);
                t.motion(10.0, 20.0);
                t.frame(1);
                t.down(2);
                t.pressure(32768);
                t.button(3, BTN_STYLUS, ButtonState::Pressed);
                t.frame(5);
                t.motion(11.5, 21.0);
                t.pressure(65535);
                t.frame(10);
                // The pen is pulled away without a separate "up".
                t.proximity_out();
                t.frame(15);
            }
            for _ in 0..100 {
                disp.flush_clients().unwrap();
                let _ = disp.dispatch_clients(&mut s);
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
        });

        let conn = Connection::from_socket(a).unwrap();
        let (globals, mut q) = registry_queue_init::<Win>(&conn).unwrap();
        let comp: cc::WlCompositor = globals.bind(&q.handle(), 1..=4, ()).unwrap();
        let _surface = comp.create_surface(&q.handle(), ());
        q.roundtrip(&mut Win).unwrap();
        let hub = PenHub::new(|| {});
        let (h, c) = (hub.clone(), conn.clone());
        std::thread::spawn(move || run(h, c).map_err(|e| e.to_string()));
        let mut ev = vec![];
        for _ in 0..250 {
            ev.extend(hub.drain());
            if ev.iter().filter(|e| matches!(e, PenEvent::Leave)).count() == 2 {
                break;
            }
            // Like winit, keep reading our own queue at the same time.
            let _ = q.flush();
            if let Some(g) = q.prepare_read() {
                let _ = g.read();
            }
            let _ = q.dispatch_pending(&mut Win);
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        server.join().unwrap();
        assert_eq!(hub.with(|s| s.devices.clone()), ["VEIKK Test Pen"]);
        let seen: Vec<_> = ev.iter().map(|e| match e {
            PenEvent::Sample(p) => format!("{:.1},{:.1} p{:.2} {}{}{}", p.pos[0], p.pos[1], p.pressure, if p.down { "D" } else { "-" }, if p.eraser { "E" } else { "-" }, p.buttons),
            PenEvent::Leave => "leave".into(),
        }).collect();
        let one = |e: &str| vec![format!("10.0,20.0 p0.00 -{e}0"), format!("10.0,20.0 p0.50 D{e}1"), format!("11.5,21.0 p1.00 D{e}1"), format!("11.5,21.0 p1.00 -{e}1"), "leave".into()];
        assert_eq!(seen, [one("-"), one("E")].concat());
    }
}
