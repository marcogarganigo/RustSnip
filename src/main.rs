#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)]

mod annotations;
mod app;
mod capture;
mod clipboard;
mod config;
mod db;
mod gfx;
mod history;
mod hotkeys;
mod icons;
mod image_tools;
mod imaging;
mod ocr;
mod overlay;
mod pin;
mod pipeline;
mod platform;
mod qr;
mod qr_ui;
mod recording;
mod scrolling;
mod settings;
mod textview;
mod theme;
mod toast;
mod upload;
mod util;
mod video_tools;
mod widgets;

fn main() {
    let code = app::run();
    std::process::exit(code);
}
