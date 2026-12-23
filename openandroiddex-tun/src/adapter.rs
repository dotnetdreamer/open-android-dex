//! The adapter every program's packets come in by.
//!
//! On the computer the app runs on, the adapter is not this crate's to make:
//! the phone's own USB tethering is, which Windows makes an adapter of by
//! itself, with no administrator's approval and nothing installed. (An
//! adapter of the computer's own was built first, a Wintun one, on
//! 2026-11-26: Windows lets nobody make one, or add a route to one, without
//! an administrator saying yes each time, and the app is a portable program
//! that asks for no such thing.) What is here is the little the engine needs
//! to know of any adapter, and the adapter of the tests on Linux.

#[cfg(target_os = "linux")]
use crate::dns;

/// The largest packet the adapter passes: an Ethernet's, as USB tethering has.
pub const MTU: u16 = 1500;

/// Windows forgets the names it has looked up. The engine's own answers are
/// among them while every program goes through the phone, and an address of
/// the engine's range is no use to a program once that has ended.
#[cfg(windows)]
pub fn forget_names() {
    #[link(name = "dnsapi", kind = "raw-dylib")]
    extern "system" {
        fn DnsFlushResolverCache() -> i32;
    }
    unsafe {
        DnsFlushResolverCache();
    }
}

#[cfg(not(windows))]
pub fn forget_names() {}

/// On Linux, for the tests in a container: the adapter is made here, and the
/// test's own script adds the routes.
#[cfg(target_os = "linux")]
pub fn open(name: &str) -> Result<tun::AsyncDevice, String> {
    let mut config = tun::Configuration::default();
    config.tun_name(name).address(dns::ADAPTER).netmask((255, 254, 0, 0)).mtu(MTU).up();
    tun::create_as_async(&config).map_err(|e| format!("The adapter was not made: {e}"))
}
