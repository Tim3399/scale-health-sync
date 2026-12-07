//! Protocol core for syncing Bluetooth body scales to Apple Health.
//!
//! Sans-IO: Swift (CoreBluetooth) does the radio work and feeds bytes in; this crate
//! decides what to write next and turns packets into [`ScaleReading`]s.
//!
//! Protocol knowledge for the Beurer BF 500 is ported from openScale
//! (<https://github.com/oliexdev/openScale>, GPL-3.0), hence this crate's license.

pub mod commands;
pub mod gatt;
pub mod measurement;
pub mod parse;
pub mod session;

#[cfg(feature = "ffi")]
mod ffi;

pub use measurement::ScaleReading;
pub use parse::ScaleDateTime;
pub use session::{Action, Bf500Session, ScaleLink, SessionError, SessionState, UserProfile};

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();
