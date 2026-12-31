//! Windows for Luxe OS programs.
//!
//! [`run`] shows a program made with Luxe UI. [`Window`] is for programs that
//! draw everything themselves.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_desktop_protocol::{Cursor, LARGEST_CLIPBOARD, PointerAction, Request, SERVICE};
use luxe_graphics::{Damage, Rect, Surface, Typeface};
use luxe_sdk::abi::Key;
use luxe_sdk::messages::{Channel, SharedPixels, Source, wait_any};
use luxe_sdk::{Error, files, sleep, time};
use luxe_ui::{App, Clipboard, Fonts, Input, Interface, Scene, Theme};

pub use luxe_desktop_protocol::{Content, Event, PointerAction as Action};

/// Where the fonts of the system are.
const FONTS: &str = "/system/fonts";

pub struct Window {
    channel: Channel,
    width: i32,
    height: i32,
    pub scale: i32,
    /// What the program draws into.
    pixels: Vec<u32>,
    /// What the compositor sees.
    shared: SharedPixels,
    /// The last picture is not on the screen yet.
    is_waiting: bool,
    /// What has been drawn since.
    damage: Damage,
    cursor: Cursor,
    clipboard: Option<(Content, String)>,
}

impl Window {
    /// Opens a window. Sizes are for the contents, before scaling.
    pub fn open(app: &str, title: &str, size: (i32, i32), min: (i32, i32)) -> Result<Self, Error> {
        let mut window = Self {
            channel: Channel::connect(SERVICE)?,
            width: 0,
            height: 0,
            scale: 1,
            pixels: Vec::new(),
            shared: SharedPixels::new(1)?,
            is_waiting: false,
            damage: Damage::new(),
            cursor: Cursor::Arrow,
            clipboard: None,
        };
        let ((width, height), (min_width, min_height)) = (size, min);
        let (app, title) = (app.into(), title.into());
        window
            .send(&Request::Create { width, height, min_width, min_height, app, title }, false)?;
        while window.width == 0 {
            window.next_event(None)?;
        }
        Ok(window)
    }

    pub fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    fn send(&self, request: &Request, with_memory: bool) -> Result<(), Error> {
        let message = request.encode();
        loop {
            match self.channel.send(&message, with_memory.then_some(&self.shared)) {
                // The compositor has to catch up.
                Err(Error::NotReady) => sleep(1000),
                result => return result,
            }
        }
    }

    /// Returns the next event. `None` means that nothing happened until
    /// `until`. After a change of size, everything has to be drawn again.
    pub fn next_event(&mut self, until: Option<u64>) -> Result<Option<Event>, Error> {
        loop {
            let (message, shared) = match self.channel.receive() {
                Ok(message) => message,
                Err(Error::NotReady) => {
                    if until.is_some_and(|until| time() >= until) {
                        return Ok(None);
                    }
                    wait_any(&[&self.channel], until)?;
                    continue;
                }
                Err(e) => return Err(e),
            };
            match Event::decode(&message) {
                Some(Event::Frame) => {
                    self.is_waiting = false;
                    self.flush()?;
                }
                Some(Event::Configure { width, height, scale, active }) => {
                    self.scale = scale;
                    if (width, height) != (self.width, self.height) {
                        self.resize(width, height)?;
                    }
                    return Ok(Some(Event::Configure { width, height, scale, active }));
                }
                Some(Event::Clipboard(content, size)) => {
                    let shared = shared.map(SharedPixels::open).transpose()?;
                    let text = shared.and_then(|shared| shared.text(size.max(0) as usize));
                    if let Some(text) = text {
                        self.clipboard = Some((content, text));
                        return Ok(Some(Event::Clipboard(content, size)));
                    }
                }
                Some(event) => return Ok(Some(event)),
                // From a newer compositor.
                None => {}
            }
        }
    }

    /// Sleeps until there is an event.
    pub fn wait(&self) -> Result<(), Error> {
        wait_any(&[&self.channel], None)
    }

    /// Sleeps until there is an event or `source` has something.
    pub fn wait_with(&self, source: &dyn Source) -> Result<(), Error> {
        wait_any(&[&self.channel, source], None)
    }

    fn resize(&mut self, width: i32, height: i32) -> Result<(), Error> {
        let count = width as usize * height as usize;
        let mut pixels = vec![0; count];
        // Keep what fits, for programs whose picture is their data.
        let kept = width.min(self.width) as usize;
        let old = self.pixels.chunks_exact(self.width.max(1) as usize);
        for (new, old) in pixels.chunks_exact_mut(width as usize).zip(old) {
            new[..kept].copy_from_slice(&old[..kept]);
        }
        self.pixels = pixels;
        self.shared = SharedPixels::new(count)?;
        (self.width, self.height) = (width, height);
        self.damage = Damage::new();
        self.send(&Request::Attach { width, height }, true)
    }

    /// The picture. Nothing shows on the screen before `present`.
    pub fn surface(&mut self) -> Surface<'_> {
        Surface::new(&mut self.pixels, self.width as u32, self.height as u32)
            .expect("the picture has the size of the window")
    }

    /// Shows the parts that were drawn. Never waits: if the last picture is
    /// still on its way, this one follows it.
    pub fn present(&mut self, parts: &Damage) -> Result<(), Error> {
        self.damage.add_all(parts);
        self.flush()
    }

    fn flush(&mut self) -> Result<(), Error> {
        if self.is_waiting || self.damage.is_empty() {
            return Ok(());
        }
        let whole = Rect::new(0, 0, self.width, self.height);
        for part in self.damage.take().parts() {
            let part = part.intersect(whole);
            for y in part.y..part.bottom() {
                let start = (y * self.width + part.x) as usize;
                self.shared.copy_in(start, &self.pixels[start..start + part.width as usize]);
            }
            if !part.is_empty() {
                self.send(&Request::Commit(part), false)?;
                self.is_waiting = true;
            }
        }
        Ok(())
    }

    pub fn set_cursor(&mut self, cursor: Cursor) -> Result<(), Error> {
        if self.cursor != cursor {
            self.cursor = cursor;
            self.send(&Request::Cursor(cursor), false)?;
        }
        Ok(())
    }

    /// Puts something on the clipboard.
    pub fn copy(&self, content: Content, text: &str) -> Result<(), Error> {
        let size = i32::try_from(text.len()).ok().filter(|size| *size <= LARGEST_CLIPBOARD);
        let size = size.ok_or(Error::TooLarge)?;
        let shared = SharedPixels::from_text(text)?;
        self.channel.send(&Request::Copy(content, size).encode(), Some(&shared))
    }

    /// Asks for the clipboard. If there is something, `Event::Clipboard` comes
    /// and [`Self::take_clipboard`] has it.
    pub fn request_clipboard(&self) -> Result<(), Error> {
        self.send(&Request::Paste, false)
    }

    pub fn take_clipboard(&mut self) -> Option<(Content, String)> {
        self.clipboard.take()
    }

    /// Opens a file or folder with the program for it, or a program by its name.
    pub fn open_path(&self, path: &str) -> Result<(), Error> {
        self.send(&Request::Open(path.into()), false)
    }

    /// Says that the program will not close after all.
    pub fn stay(&self) -> Result<(), Error> {
        self.send(&Request::Stay, false)
    }

    /// Tells the desktop to read its settings again.
    pub fn reload_desktop(&self) -> Result<(), Error> {
        self.send(&Request::Reload, false)
    }

    pub fn set_title(&self, title: &str) -> Result<(), Error> {
        self.send(&Request::Title(title.into()), false)
    }
}

/// Loads the fonts of the system.
pub fn load_fonts() -> Result<Fonts, Error> {
    let load = |name: &str| {
        let data = files::read(&alloc::format!("{FONTS}/{name}.ttf"))?;
        Typeface::parse(data).ok_or(Error::DiskProblem)
    };
    Ok(Fonts {
        regular: load("Inter-Regular")?,
        medium: load("Inter-Medium")?,
        semibold: load("Inter-SemiBold")?,
        light: load("InterDisplay-Light")?,
    })
}

/// Shows a program in a window until somebody closes it.
pub fn run<A: App>(
    mut app: A,
    name: &str,
    title: &str,
    size: (i32, i32),
    min: (i32, i32),
) -> Result<(), Error> {
    let mut fonts = load_fonts()?;
    let mut window = Window::open(name, title, size, min)?;
    let mut interface = Interface::new(Theme::DARK);
    let mut shown = Scene::default();
    let mut next_tick = app.timer().map(|(every, _)| time() + every);
    loop {
        (interface.size, interface.scale) = (window.size(), window.scale);
        let scene = interface.picture(&app.view(), &mut fonts);
        let changes = scene.changes_since(&shown);
        if !changes.is_empty() {
            scene.draw(&mut window.surface(), &mut fonts, &changes);
            window.present(&changes)?;
            shown = scene;
        }

        // Several events in a row lead to one new picture.
        let mut until = next_tick;
        while let Some(event) = window.next_event(until)? {
            until = Some(0);
            let input = match event {
                Event::Close => return Ok(()),
                Event::Configure { active, .. } => {
                    // The picture was thrown away if the size is different.
                    (interface.size, interface.scale) = (window.size(), window.scale);
                    Input::Active(active)
                }
                Event::Key { key, modifiers } => Input::Key(key, modifiers),
                Event::Pointer { x, y, action } => match action {
                    PointerAction::Move => Input::Move(x, y),
                    PointerAction::Press(0) => Input::Press(x, y),
                    PointerAction::Release(0) => Input::Release(x, y),
                    PointerAction::Leave => Input::Leave,
                    PointerAction::Wheel(steps) => Input::Wheel(steps),
                    _ => continue,
                },
                Event::Clipboard(..) => {
                    if let Some((_, text)) = window.take_clipboard() {
                        let message = interface.paste(&app.view(), &text, &mut fonts);
                        if let Some(message) = message.or_else(|| app.paste(&text)) {
                            app.update(message);
                        }
                    }
                    continue;
                }
                Event::Frame => continue,
            };
            let view = app.view();
            let mut message = interface.handle(&view, input, &mut fonts);
            match interface.take_clipboard() {
                Some(Clipboard::Copy(text)) => window.copy(Content::Text, &text)?,
                Some(Clipboard::Paste) => window.request_clipboard()?,
                None if message.is_none() && !interface.is_typing(&view, &mut fonts) => {
                    if let Input::Key(key, modifiers) = input {
                        message = app.key(key, modifiers);
                        if message.is_none() && key == Key::Control('v') {
                            window.request_clipboard()?;
                        }
                    }
                }
                None => {}
            }
            let is_text = interface.is_over_text(&view, &mut fonts);
            window.set_cursor(if is_text { Cursor::Text } else { Cursor::Arrow })?;
            if let Some(message) = message {
                app.update(message);
                if let Some(text) = app.take_copy() {
                    window.copy(Content::Text, &text)?;
                }
                if let Some(path) = app.take_path() {
                    window.open_path(&path)?;
                }
                if app.is_new_page() {
                    interface.scroll_to_start();
                }
                if app.changes_desktop() {
                    window.reload_desktop()?;
                }
            }
        }
        if let Some(tick) = next_tick
            && time() >= tick
            && let Some((every, message)) = app.timer()
        {
            app.update(message);
            // Skip what was missed instead of catching up.
            next_tick = Some(tick.max(time().saturating_sub(every)) + every);
        } else {
            next_tick = match (next_tick, app.timer()) {
                (_, None) => None,
                (None, Some((every, _))) => Some(time() + every),
                (tick, _) => tick,
            };
        }
    }
}

pub use luxe_desktop_protocol::Cursor as PointerShape;
