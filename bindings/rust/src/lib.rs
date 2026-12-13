//! Safe ownership over the desktop Gua Core, Runtime and optional Testing C ABIs.
#![deny(unsafe_op_in_unsafe_fn)]

#[allow(
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    dead_code,
    clippy::all
)]
mod ffi {
    include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
}

mod support;
#[macro_use]
mod context;
mod action;
mod clock;
#[cfg(feature = "schemas")]
pub mod distribution;
mod frame;
mod input;
mod observe;
mod spatial;
#[cfg(feature = "testing")]
pub mod testing;

pub use action::*;
pub use clock::*;
pub use context::*;
pub use frame::*;
pub use input::*;
pub use observe::*;
pub use serde_json::{Value as Json, json};
pub use spatial::*;
pub use support::{Error, Result, build_info, ensure_compatible, version};
