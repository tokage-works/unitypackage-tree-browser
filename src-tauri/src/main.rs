#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    uptb_lib::handle_installer();
    uptb_lib::run()
}
