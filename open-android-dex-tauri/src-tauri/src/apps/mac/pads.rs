//! Whether a game controller is plugged into this Mac or connected to it: a
//! look at macOS's own list of such devices. None of them is opened for it, and
//! nothing runs between two calls of macOS's, so that a window without a
//! controller pays nothing for one. Reading them is apps/gamepad.rs's, once
//! there is one.

use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};
use std::sync::{Mutex, OnceLock};

use dispatch2::DispatchQueue;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString};
use objc2_io_kit::{
    kHIDPage_GenericDesktop, kHIDUsage_GD_GamePad, kHIDUsage_GD_Joystick, kHIDUsage_GD_MultiAxisController,
    kIOHIDDeviceUsageKey, kIOHIDDeviceUsagePageKey, kIOHIDOptionsTypeNone, IOHIDDevice, IOHIDManager, IOReturn,
};

/// Those there are now, by where macOS keeps each one's entry.
static THERE: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static CHANGED: OnceLock<fn()> = OnceLock::new();

/// Whether there is one, as [`watch`] has it: before that is asked for, none.
pub fn there() -> bool {
    !THERE.lock().unwrap().is_empty()
}

/// From now on, and for as long as the program runs, `changed` is called as
/// one comes or goes; for those there are already, a moment from now.
pub fn watch(changed: fn()) {
    if CHANGED.set(changed).is_err() {
        return;
    }
    // Not on the main thread: for the first one there is, macOS loads what
    // could open it, a third of a second in which the window would stand still.
    let queue = DispatchQueue::new("controllers", None);
    let own = queue.clone();
    queue.exec_async(move || {
        let manager = IOHIDManager::new(None, kIOHIDOptionsTypeNone);
        // The kinds the reader takes for controllers (gilrs).
        let kinds = [kHIDUsage_GD_Joystick, kHIDUsage_GD_GamePad, kHIDUsage_GD_MultiAxisController].map(kind);
        // SAFETY: an array of dictionaries is what is asked for; the two callbacks use no context.
        unsafe {
            manager.set_device_matching_multiple(Some(CFArray::from_retained_objects(&kinds).as_opaque()));
            manager.register_device_matching_callback(Some(came), null_mut());
            manager.register_device_removal_callback(Some(went), null_mut());
            manager.set_dispatch_queue(&own);
        }
        manager.activate();
        // It has to outlive its callbacks, which end with the program.
        std::mem::forget(manager);
    });
}

fn kind(usage: u32) -> CFRetained<CFDictionary<CFString, CFNumber>> {
    let name = |key: &'static std::ffi::CStr| CFString::from_str(key.to_str().unwrap_or_default());
    CFDictionary::from_slices(
        &[&*name(kIOHIDDeviceUsagePageKey), &*name(kIOHIDDeviceUsageKey)],
        &[&*CFNumber::new_i32(kHIDPage_GenericDesktop as i32), &*CFNumber::new_i32(usage as i32)],
    )
}

unsafe extern "C-unwind" fn came(_: *mut c_void, _: IOReturn, _: *mut c_void, device: NonNull<IOHIDDevice>) {
    let entry = device.as_ptr() as usize;
    let mut there = THERE.lock().unwrap();
    // One that is two of the kinds comes once for each.
    if !there.contains(&entry) {
        there.push(entry);
        drop(there);
        tell();
    }
}

unsafe extern "C-unwind" fn went(_: *mut c_void, _: IOReturn, _: *mut c_void, device: NonNull<IOHIDDevice>) {
    let entry = device.as_ptr() as usize;
    THERE.lock().unwrap().retain(|e| *e != entry);
    tell();
}

fn tell() {
    if let Some(changed) = CHANGED.get() {
        changed();
    }
}
