//! Core OS services: logging, sync, telemetry, tunables, optimizer, model.

pub mod bench;
pub mod config;
pub mod log;
pub mod model;
pub mod optimize;
pub mod sync;
pub mod telemetry;
pub mod tune;
pub mod json;
pub mod rng;
pub mod task;
pub mod kexec;
pub mod persist;
pub mod bg;
pub mod lend;
