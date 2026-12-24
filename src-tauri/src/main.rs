// Keep development console output, but ship a native Windows GUI executable.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    pkb_lib::run();
}
