#![cfg_attr(all(not(test), not(feature = "std")), no_std)]

#[cfg(feature = "alloc")]
extern crate alloc;

mod buffer;
mod data;
mod status;

pub use buffer::TranslatedValueBuffer;
pub use data::{SensorData, SensorError};
pub use status::SensorStatus;
