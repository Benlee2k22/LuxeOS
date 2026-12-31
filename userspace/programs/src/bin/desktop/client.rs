use alloc::string::String;

use luxe_desktop_protocol::{Content, Cursor, Event, Request};
use luxe_graphics::Rect;
use luxe_sdk::Error;
use luxe_sdk::messages::{Channel, SharedPixels};
use luxe_window_manager::WindowId;

/// The contents of a window.
pub struct Buffer {
    pub pixels: SharedPixels,
    pub width: i32,
    pub height: i32,
}

/// A program with a window, or one that has just connected.
pub struct Client {
    pub channel: Channel,
    pub window: Option<WindowId>,
    pub title: String,
    /// The name of the program, as it says itself.
    pub app: String,
    /// Something was drawn, so the window can appear.
    pub is_drawn: bool,
    pub buffer: Option<Buffer>,
    pub cursor: Cursor,
    /// Size and activity that the program knows about.
    pub told: Option<(i32, i32, bool)>,
    /// It waits to hear that its picture is on the screen.
    pub wants_frame: bool,
    /// Text that came with the last request.
    pub text: Option<String>,
    /// The connection has ended or the program broke the rules.
    pub is_gone: bool,
}

impl Client {
    pub fn new(channel: Channel) -> Self {
        Self {
            channel,
            window: None,
            title: String::new(),
            app: String::new(),
            is_drawn: false,
            buffer: None,
            cursor: Cursor::Arrow,
            told: None,
            wants_frame: false,
            text: None,
            is_gone: false,
        }
    }

    /// Sends an event. Returns whether it is on its way. A program that does not
    /// keep up misses some.
    pub fn send(&mut self, event: &Event) -> bool {
        match self.channel.send(&event.encode(), None) {
            Ok(()) => true,
            Err(Error::NotReady) => false,
            Err(_) => {
                self.is_gone = true;
                false
            }
        }
    }

    /// Sends the clipboard.
    pub fn send_text(&mut self, content: Content, text: &str) {
        if let Ok(shared) = SharedPixels::from_text(text) {
            let event = Event::Clipboard(content, text.len() as i32);
            // A program that does not keep up can ask again.
            let _ = self.channel.send(&event.encode(), Some(&shared));
        }
    }

    /// Takes the next request. Handles everything that only concerns the client.
    pub fn next_request(&mut self) -> Option<Request> {
        let (message, handle) = match self.channel.receive() {
            Ok(message) => message,
            Err(Error::NotReady) => return None,
            Err(_) => {
                self.is_gone = true;
                return None;
            }
        };
        let Some(request) = Request::decode(&message) else {
            self.is_gone = true;
            return None;
        };
        let pixels = handle.and_then(|handle| SharedPixels::open(handle).ok());
        if let Request::Copy(_, size) = request {
            self.text = pixels.as_ref().and_then(|shared| shared.text(size as usize));
        }
        if let Request::Attach { width, height } = request {
            // Never trust the size that a program claims.
            match pixels.filter(|pixels| pixels.len() >= width as usize * height as usize) {
                Some(pixels) => self.buffer = Some(Buffer { pixels, width, height }),
                None => self.is_gone = true,
            }
        }
        Some(request)
    }
}

impl Buffer {
    /// Copies the visible part of a row to `into`, which starts at `x`.
    pub fn row(&self, x: i32, y: i32, into: &mut [u32]) {
        let row = Rect::new(x, y, into.len() as i32, 1);
        let there = row.intersect(Rect::new(0, 0, self.width, self.height));
        if there == row {
            self.pixels.copy_out((y * self.width + x) as usize, into);
        }
    }
}
