//! Userspace support for GMK game controllers.
//!
//! The crate is split into a transport layer ([`usb`]), a strict report
//! decoder ([`protocol`]), host-independent mapping and configuration,
//! virtual output ([`output`]), and the command-line interface ([`cli`]).

pub mod bindings;
pub mod cli;
pub mod config;
pub mod keys;
pub mod mapping;
pub mod output;
pub mod protocol;
pub mod usb;
