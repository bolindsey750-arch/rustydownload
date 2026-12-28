//! rustydownload's engine: transfers, queue, torrents, add-ons and remote control.

pub mod addons;
pub mod checksum;
pub mod engine;
mod ftp;
pub mod hls;
pub mod http;
pub mod limiter;
pub mod media;
pub mod model;
pub mod server;
pub mod settings;
pub mod tools;
pub mod torrent;
pub mod transfer;
pub mod util;

pub use engine::{Engine, Event};

#[cfg(test)]
mod tests;
