//! Whether a game controller is plugged into this computer or connected to it:
//! a look at the list of such devices that Windows keeps for every program
//! (raw input). No library is loaded for it, none of the devices is opened, and
//! nothing runs between two looks. Reading them is apps/gamepad.rs's, once
//! there is one.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::UI::Input::{
    GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RIDI_DEVICEINFO, RID_DEVICE_INFO, RIM_TYPEHID,
};

pub fn there() -> bool {
    let each = size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut n = 0u32;
    // SAFETY: with no list, only how many there are is written.
    if unsafe { GetRawInputDeviceList(None, &mut n, each) } == u32::MAX {
        return false;
    }
    // Room for some that are plugged in between the two calls.
    n += 8;
    let mut list = vec![RAWINPUTDEVICELIST::default(); n as usize];
    // SAFETY: the list has the room that is said.
    let got = unsafe { GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut n, each) };
    if got == u32::MAX {
        return false;
    }
    list.iter().take(got as usize).filter(|d| d.dwType == RIM_TYPEHID).any(|d| {
        let mut info = RID_DEVICE_INFO { cbSize: size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
        let mut room = info.cbSize;
        // SAFETY: `info` is what this question is answered with, and says its size.
        let said = unsafe { GetRawInputDeviceInfoW(Some(d.hDevice), RIDI_DEVICEINFO, Some(&mut info as *mut _ as *mut c_void), &mut room) };
        // SAFETY: a device of this kind fills in this half of the union.
        said != u32::MAX && said != 0 && info.dwType == RIM_TYPEHID && unsafe { is_controller(info.Anonymous.hid.usUsagePage, info.Anonymous.hid.usUsage) }
    })
}

/// What a device says it is, in the words of the USB standard (HID Usage
/// Tables): a joystick or a gamepad. The many-axis controller beside them is a
/// 3D mouse, which is none to the reader either (gamepad.rs, `usable`).
fn is_controller(page: u16, usage: u16) -> bool {
    const GENERIC_DESKTOP: u16 = 0x01;
    const JOYSTICK: u16 = 0x04;
    const GAMEPAD: u16 = 0x05;
    page == GENERIC_DESKTOP && matches!(usage, JOYSTICK | GAMEPAD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_joystick_and_a_gamepad_are_controllers() {
        assert!(is_controller(1, 4) && is_controller(1, 5));
        // A mouse, a keyboard, a 3D mouse, a headset's buttons, a touch screen.
        for (page, usage) in [(1, 2), (1, 6), (1, 8), (0x0c, 1), (0x0d, 4), (0x0d, 5)] {
            assert!(!is_controller(page, usage), "{page}/{usage}");
        }
    }

    #[test]
    fn the_list_can_be_looked_at() {
        // Whatever is plugged in here: the question is answered, the same twice.
        assert_eq!(there(), there());
    }
}
