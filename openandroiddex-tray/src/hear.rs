//! macOS: where a phone on the Wi-Fi can be reached, asked of the system itself and not of adb.
//!
//! adb's server listens for the phones' announcements in its own way. One that macOS kept from the network when it started
//! hears nothing for minutes, also when the person allows it a second later (adb 37 on macOS 26, 2026-12-25). It can reach
//! a phone at once all the same, when it is told where that is. The system knows.

use std::ffi::{c_char, c_int, c_uchar, c_void, CStr, CString};
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

#[repr(C)]
struct Wait {
    fd: c_int,
    events: i16,
    came: i16,
}

type Heard = extern "C" fn(*mut c_void, u32, u32, i32, *const c_char, *const c_char, *const c_char, *mut c_void);
type Found = extern "C" fn(*mut c_void, u32, u32, i32, *const c_char, *const c_char, u16, u16, *const c_uchar, *mut c_void);

// <dns_sd.h> and <poll.h>, in the library every program has.
extern "C" {
    fn DNSServiceBrowse(sd: *mut *mut c_void, flags: u32, interface: u32, kind: *const c_char, domain: *const c_char, heard: Heard, of: *mut c_void) -> i32;
    fn DNSServiceResolve(sd: *mut *mut c_void, flags: u32, interface: u32, name: *const c_char, kind: *const c_char, domain: *const c_char, found: Found, of: *mut c_void) -> i32;
    fn DNSServiceRefSockFD(sd: *mut c_void) -> c_int;
    fn DNSServiceProcessResult(sd: *mut c_void) -> i32;
    fn DNSServiceRefDeallocate(sd: *mut c_void);
    fn poll(what: *mut Wait, n: u32, ms: c_int) -> c_int;
}

const KIND: &CStr = c"_adb-tls-connect._tcp";

/// Reads answers until `through` says how long to go on waiting, and it is nothing any more. Gives `sd` back.
///
/// SAFETY: `sd` has just been opened, and what its answers are written to lives until this returns.
unsafe fn listen(sd: *mut c_void, mut through: impl FnMut() -> Duration) {
    loop {
        let left = through();
        let mut w = Wait { fd: DNSServiceRefSockFD(sd), events: 1, came: 0 };
        if left.is_zero() || poll(&mut w, 1, left.as_millis() as c_int) < 1 || DNSServiceProcessResult(sd) != 0 {
            break;
        }
    }
    DNSServiceRefDeallocate(sd);
}

/// The names under which phones announce their Wireless debugging now: `adb-<number>-<six letters>`.
/// None are heard for as long as macOS has not been told that this program may.
fn names(limit: Duration) -> Vec<String> {
    extern "C" fn heard(_: *mut c_void, flags: u32, _: u32, error: i32, name: *const c_char, _: *const c_char, _: *const c_char, of: *mut c_void) {
        const ADD: u32 = 2;
        if error == 0 && flags & ADD != 0 && !name.is_null() {
            // SAFETY: `of` is the list below; `name` is a C text of the system's.
            unsafe { (*of.cast::<Vec<String>>()).push(CStr::from_ptr(name).to_string_lossy().into_owned()) }
        }
    }
    let mut all: Vec<String> = Vec::new();
    let of = std::ptr::addr_of_mut!(all);
    let mut sd = std::ptr::null_mut();
    let until = Instant::now() + limit;
    // SAFETY: as <dns_sd.h> has it; `all` is only read here between two answers.
    unsafe {
        if DNSServiceBrowse(&mut sd, 0, 0, KIND.as_ptr(), std::ptr::null(), heard, of.cast()) == 0 {
            // Once one has come the others follow in the same moment.
            listen(sd, || if (*of).is_empty() { until.saturating_duration_since(Instant::now()) } else { Duration::from_millis(150) });
        }
    }
    all.sort();
    all.dedup();
    all
}

/// Where the one announced as `name` is: `192.168.1.22:46035`.
fn place(name: &str) -> Option<String> {
    extern "C" fn found(_: *mut c_void, _: u32, _: u32, error: i32, _: *const c_char, host: *const c_char, port: u16, _: u16, _: *const c_uchar, of: *mut c_void) {
        if error == 0 && !host.is_null() {
            // SAFETY: `of` is the place below; `host` is a C text of the system's.
            unsafe { *of.cast::<Option<(String, u16)>>() = Some((CStr::from_ptr(host).to_string_lossy().into_owned(), u16::from_be(port))) }
        }
    }
    let name = CString::new(name).ok()?;
    let mut at: Option<(String, u16)> = None;
    let of = std::ptr::addr_of_mut!(at);
    let mut sd = std::ptr::null_mut();
    let until = Instant::now() + Duration::from_secs(1);
    // SAFETY: as above.
    unsafe {
        if DNSServiceResolve(&mut sd, 0, 0, name.as_ptr(), KIND.as_ptr(), c"local.".as_ptr(), found, of.cast()) == 0 {
            listen(sd, || if (*of).is_none() { until.saturating_duration_since(Instant::now()) } else { Duration::ZERO });
        }
    }
    let (host, port) = at?;
    // `Android-2.local.`, which the system looks up like any other name.
    let all = (host.trim_end_matches('.'), port).to_socket_addrs().ok()?;
    all.into_iter().find(|a| a.is_ipv4()).map(|a| a.to_string())
}

/// Where the phone with this number says it is, as adb would list it: the name it announces, and the address. An old
/// announcement can still be there beside the new one, so there can be several.
pub fn ways(number: &str, limit: Duration) -> Vec<(String, String)> {
    let begins = format!("adb-{number}-");
    names(limit).into_iter().filter(|n| n.starts_with(&begins)).filter_map(|n| place(&n).map(|at| (n, at))).collect()
}

#[cfg(test)]
mod tests {
    /// By hand, on a Mac with a phone on the same Wi-Fi: `OADX_NUMBER=… cargo test --lib hear -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn who_is_there() {
        let limit = std::time::Duration::from_secs(3);
        let began = std::time::Instant::now();
        println!("{} announced after {:?}", super::names(limit).len(), began.elapsed());
        let number = std::env::var("OADX_NUMBER").unwrap_or_default();
        println!("{:?} after {:?}", super::ways(&number, limit), began.elapsed());
    }
}
