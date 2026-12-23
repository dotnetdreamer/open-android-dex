//! Every program on the computer online through the phone.
//!
//! The Internet tab's own way points Windows' proxy setting at a relay, and
//! a program that does not follow that setting goes out by the computer's
//! own network. This crate is the other half. The phone's USB tethering gives
//! the computer a network adapter that Windows sends every program's packets
//! into, with no administrator's approval; the phone's half of the app takes
//! those packets where Android's tethering would send them on
//! (openandroiddex-wmd, NetTap) and passes them here over adb. Here each
//! connection is made again and handed to the same relay. Then every program
//! goes out the way the phone itself does, the phone's VPN included.
//!
//! - [`link`]: the packets, to and from the phone, over a connection
//! - [`engine`]: the packets made into connections to the relay
//! - [`dns`]: the engine's own answers to name questions
//! - [`owner`]: which program a connection belongs to
//! - [`adapter`]: what the engine knows of the adapter, and the tests' own on Linux

pub mod adapter;
pub mod dns;
pub mod engine;
pub mod link;
pub mod owner;
