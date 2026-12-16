//! Stateless handset rules shared by the Android launchers. The caller
//! supplies monotonic time in milliseconds. No global state, heap, system
//! clock, locale, Android APIs, or dependency on display services.
#![no_std]
#![forbid(unsafe_code)]

pub mod clock;
pub mod desktop;
pub mod finder;
pub mod gesture;
pub mod hardware;
pub mod motion;
pub mod preferences;
pub mod recents;
pub mod shade;
pub mod units;
pub mod window;
