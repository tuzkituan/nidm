//! Download engine: segmented, resumable HTTP downloads with a queue,
//! a global speed limit and a daily schedule.

mod download;
pub mod ipc;
mod limit;
mod manager;
mod probe;
pub mod schedule;
mod store;

pub use manager::{Connection, Event, Item, Manager};
pub use store::{AddRequest, Paths, Schedule, Settings, Status};
