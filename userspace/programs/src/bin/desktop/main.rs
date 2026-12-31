//! The Luxe Compositor: puts the windows of all programs on the screen and
//! gives each program its share of mouse and keyboard.
//!
//! Only the parts of the screen that have changed are drawn again.
#![no_std]
#![no_main]

extern crate alloc;

mod client;
mod desktop;
mod frame;
mod ghost;
mod look;
mod menu;
mod pointer;
mod shortcuts;
mod start;
mod status;
mod taskbar;

use luxe_sdk::messages::{Listener, OwnScreen};
use luxe_sdk::{Error, fail, print};

luxe_sdk::program!(main);

fn main() {
    let fonts = match luxe_window::load_fonts() {
        Ok(fonts) => fonts,
        Err(e) => fail!("Cannot load the fonts: {e}"),
    };
    let listener = match Listener::new(luxe_desktop_protocol::SERVICE) {
        Ok(listener) => listener,
        Err(Error::AlreadyExists) => fail!("The desktop is running already"),
        Err(e) => fail!("Cannot offer windows: {e}"),
    };
    let screen = match OwnScreen::take() {
        Ok(screen) => screen,
        Err(e) => fail!("Cannot use the screen: {e}"),
    };
    let (width, height) = (screen.info.width, screen.info.height);
    let mut desktop = desktop::Desktop::new(screen, listener, fonts);
    print!("The desktop is open");
    let result = desktop.run();
    let figures = desktop.figures();
    // The console comes back here.
    drop(desktop);
    if let Err(e) = result {
        fail!("The desktop has a problem: {e}");
    }
    print!("Desktop {width} × {height}: {figures}");
}
