#![cfg(windows)]

mod app;
mod bluetooth;
mod frame;
mod preferences;
mod protocol;
mod session;
mod tray;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
