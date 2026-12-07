#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ble;
mod config;
mod i18n;
mod osc;
mod pulse;
mod service;
#[cfg(windows)]
mod single_instance;
mod ui;
#[cfg(windows)]
mod vrcx;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    let Some(_instance) = single_instance::Instance::acquire()? else {
        return Ok(());
    };
    ui::run()
}
