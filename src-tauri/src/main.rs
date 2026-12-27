// Jendela konsol hitam tidak ikut muncul di Windows saat rilis.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    kodiopdf_lib::run()
}
