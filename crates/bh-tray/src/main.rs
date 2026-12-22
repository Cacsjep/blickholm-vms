//! The program of the tray app. Everything it does is in the library.

// Without this Windows opens a console window beside the icon. A debug build keeps it for the log.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    bh_tray::run()
}
