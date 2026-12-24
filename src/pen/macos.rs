//! macOS pen pressure. Position and clicks arrive as ordinary mouse events; a local
//! event monitor reads the pressure that comes with them.

use super::PenHub;
use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventSubtype, NSEventType, NSPointingDeviceType};
use std::ptr::NonNull;

pub fn install(hub: PenHub) {
    hub.with(|s| s.backend = "macOS NSEvent");
    let mask = NSEventMask::LeftMouseDown | NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp | NSEventMask::MouseMoved | NSEventMask::TabletProximity;
    let block = RcBlock::new(move |ev: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit passes a valid event that outlives this call.
        let e = unsafe { ev.as_ref() };
        if e.r#type() == NSEventType::TabletProximity {
            let eraser = e.pointingDeviceType() == NSPointingDeviceType::Eraser;
            hub.with(|s| s.ambient_eraser = eraser);
        } else {
            let pen = e.subtype() == NSEventSubtype::TabletPoint;
            let p = pen.then(|| e.pressure());
            hub.with(|s| s.ambient_pressure = p);
        }
        ev.as_ptr()
    });
    // SAFETY: the block returns the event unchanged, as the API requires.
    let m = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    std::mem::forget(m); // lives as long as the app
}
