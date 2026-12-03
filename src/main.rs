// Palm — a native AI software studio for macOS.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result<()> {
    palm::run()
}
