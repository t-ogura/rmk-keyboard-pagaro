//! Log macros that go to defmt (feature `swd-log`) or to the `log` crate
//! (feature `usb-log`).
//!
//! Format strings must be valid for both: `{}` for integers and strings,
//! `{:?}` for anything else. A type printed with `{:?}` needs `Debug`, and
//! `defmt::Format` under `swd-log`.
//!
//! No call with an effect inside a log macro: under `usb-log` the arguments
//! of a level that is compiled out are not evaluated (debug always, info with
//! `quiet-log`), under `swd-log` they are. Bind the value first, log it after.

#[cfg(all(feature = "swd-log", feature = "usb-log"))]
compile_error!("`swd-log` and `usb-log` exclude each other: build `usb-log` with --no-default-features.");
#[cfg(not(any(feature = "swd-log", feature = "usb-log")))]
compile_error!("One of the features `swd-log` (default) and `usb-log` is needed.");
#[cfg(all(feature = "quiet-log", not(feature = "usb-log")))]
compile_error!("`quiet-log` is for `usb-log` builds: it does nothing to the defmt log.");
#[cfg(all(feature = "quiet-log", feature = "bench"))]
compile_error!("`quiet-log` leaves out the info lines, and `bench` reports in info lines.");

#[allow(unused_macros)]
macro_rules! debug {
    ($($x:tt)*) => {{
        #[cfg(feature = "swd-log")]
        ::defmt::debug!($($x)*);
        #[cfg(feature = "usb-log")]
        ::log::debug!($($x)*);
    }};
}

#[allow(unused_macros)]
macro_rules! info {
    ($($x:tt)*) => {{
        #[cfg(feature = "swd-log")]
        ::defmt::info!($($x)*);
        #[cfg(feature = "usb-log")]
        ::log::info!($($x)*);
    }};
}

#[allow(unused_macros)]
macro_rules! warn {
    ($($x:tt)*) => {{
        #[cfg(feature = "swd-log")]
        ::defmt::warn!($($x)*);
        #[cfg(feature = "usb-log")]
        ::log::warn!($($x)*);
    }};
}

#[allow(unused_macros)]
macro_rules! error {
    ($($x:tt)*) => {{
        #[cfg(feature = "swd-log")]
        ::defmt::error!($($x)*);
        #[cfg(feature = "usb-log")]
        ::log::error!($($x)*);
    }};
}
