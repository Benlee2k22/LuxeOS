use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_desktop_protocol::{Event, PointerAction, Request};
use luxe_graphics::{Damage, Rect, Surface, palette};
use luxe_sdk::abi::{InputEvent, Key, Modifiers};
use luxe_sdk::messages::{Listener, OwnScreen, Source, wait_any};
use luxe_sdk::programs::Program;
use luxe_sdk::streams::{ERRORS, pipe};
use luxe_sdk::{Error, complain, time};
use luxe_ui::Fonts;
use luxe_window_manager::{Manager, Outcome, Part, Place, WindowId};

use crate::background::Background;
use crate::client::Client;
use crate::frame::{Look, Style};
use crate::menu::{Choice, Menu};
use crate::pointer::{Pointer, Shape};

/// Shortest time between two pictures, in microseconds. Enough for screens
/// with 144 pictures per second.
const FRAME: u64 = 6_900;
/// Requests to handle for one program before the others get their turn.
const MOST_REQUESTS: usize = 64;

/// What was on the screen for one window. A difference means that it has to be
/// drawn again.
#[derive(Clone, PartialEq)]
struct Drawn {
    id: WindowId,
    frame: Rect,
    is_placed: bool,
    is_active: bool,
    hovered: Option<Part>,
    title: String,
}

pub struct Desktop {
    screen: OwnScreen,
    listener: Listener,
    fonts: Fonts,
    background: Background,
    style: Style,
    manager: Manager,
    clients: Vec<Client>,
    /// The picture in memory, without waiting for the slow screen memory.
    picture: Vec<u32>,
    damage: Damage,
    drawn: Vec<Drawn>,
    pointer: Pointer,
    position: (i32, i32),
    drawn_position: Rect,
    preview: Option<Rect>,
    menu: Option<Menu>,
    /// The window that a mouse button was pressed in gets all movements.
    held: Option<WindowId>,
    /// The window under the mouse.
    over: Option<WindowId>,
    /// Somebody chose to go back to the terminal.
    is_over: bool,
    pictures: u64,
    total_time: u64,
    longest: u64,
}

impl Desktop {
    pub fn new(screen: OwnScreen, listener: Listener, fonts: Fonts) -> Self {
        let scale = screen.info.scale as i32;
        let area = Rect::new(0, 0, screen.info.width as i32, screen.info.height as i32);
        let position = (area.width / 2, area.height / 2 + 120 * scale);
        let mut damage = Damage::new();
        damage.add(area);
        Self {
            background: Background::load(scale),
            style: Style::new(scale),
            manager: Manager::new(area, scale),
            clients: Vec::new(),
            picture: vec![0; (area.width * area.height) as usize],
            damage,
            drawn: Vec::new(),
            pointer: Pointer::new(Shape::Arrow, scale),
            position,
            drawn_position: Rect::default(),
            preview: None,
            menu: None,
            held: None,
            over: None,
            is_over: false,
            pictures: 0,
            total_time: 0,
            longest: 0,
            screen,
            listener,
            fonts,
        }
    }

    fn area(&self) -> Rect {
        Rect::new(0, 0, self.screen.info.width as i32, self.screen.info.height as i32)
    }

    /// Real measurements for the person who leaves the desktop.
    pub fn figures(&self) -> String {
        let average = self.total_time / self.pictures.max(1);
        let (pictures, longest) = (self.pictures, self.longest);
        format!(
            "{pictures} pictures, {}.{:02} ms on average, {}.{:02} ms at most",
            average / 1000,
            average % 1000 / 10,
            longest / 1000,
            longest % 1000 / 10
        )
    }

    pub fn run(&mut self) -> Result<(), Error> {
        self.start("gallery");
        let mut last_picture = 0;
        while !self.is_over {
            while let Ok(event) = self.screen.next_event() {
                self.handle_input(event);
            }
            while let Ok(channel) = self.listener.accept() {
                self.clients.push(Client::new(channel));
            }
            let more = self.handle_requests();
            self.remove_gone();
            self.follow_changes();

            let now = time();
            let next_picture = last_picture + FRAME;
            if !self.damage.is_empty() && now >= next_picture {
                self.draw();
                last_picture = now;
                continue;
            }
            if more {
                continue;
            }
            let until = (!self.damage.is_empty()).then_some(next_picture);
            let mut sources: Vec<&dyn Source> = vec![&self.screen, &self.listener];
            sources.extend(self.clients.iter().map(|client| &client.channel as &dyn Source));
            wait_any(&sources, until)?;
        }
        Ok(())
    }

    fn start(&mut self, name: &str) {
        // Programs with windows have no input. Their errors go to the terminal.
        let Ok((input, _)) = pipe() else { return };
        let path = format!("/system/programs/{name}");
        if let Err(e) = Program::start(&path, "", [input.stream(), ERRORS, ERRORS], true) {
            complain!("Cannot start {name}: {e}");
        }
    }

    fn client(&mut self, id: WindowId) -> Option<&mut Client> {
        self.clients.iter_mut().find(|client| client.window == Some(id))
    }

    // Programs.

    /// Returns whether some program has more to say.
    fn handle_requests(&mut self) -> bool {
        let mut more = false;
        for index in 0..self.clients.len() {
            let mut left = MOST_REQUESTS;
            while left > 0
                && let Some(request) = self.clients[index].next_request()
            {
                self.handle_request(index, request);
                left -= 1;
            }
            more |= left == 0;
        }
        more
    }

    fn handle_request(&mut self, index: usize, request: Request) {
        let scale = self.style.scale;
        let client = &mut self.clients[index];
        match (request, client.window) {
            (Request::Create { width, height, min_width, min_height, title }, None) => {
                let size = (width * scale, height * scale);
                client.title = title;
                client.window =
                    Some(self.manager.open(size, (min_width * scale, min_height * scale)));
            }
            (Request::Commit(part), Some(id)) => {
                client.wants_frame = true;
                if let Some(window) = self.manager.find(id).filter(|w| !w.minimized) {
                    let content = self.manager.content(window.frame);
                    self.damage.add(part.moved(content.x, content.y).intersect(content));
                }
            }
            // The whole window changes its look with new memory.
            (Request::Attach { .. }, Some(id)) => self.damage_window(id),
            (Request::Title(title), Some(_)) => client.title = title,
            (Request::Cursor(cursor), Some(_)) => client.cursor = cursor,
            // Everything else needs a window, and there is one per connection.
            _ => client.is_gone = true,
        }
    }

    fn damage_window(&mut self, id: WindowId) {
        if let Some(window) = self.manager.find(id) {
            self.damage.add(self.style.area(window.frame, window.place.is_some()));
        }
    }

    fn remove_gone(&mut self) {
        while let Some(index) = self.clients.iter().position(|client| client.is_gone) {
            let client = self.clients.swap_remove(index);
            if let Some(id) = client.window {
                self.manager.close(id);
                self.held = self.held.filter(|&held| held != id);
                self.over = self.over.filter(|&over| over != id);
            }
        }
    }

    // Mouse and keyboard.

    fn handle_input(&mut self, event: InputEvent) {
        let area = self.area();
        match event {
            InputEvent::Motion { x, y } => {
                self.position.0 = (self.position.0 + x).clamp(0, area.width - 1);
                self.position.1 = (self.position.1 + y).clamp(0, area.height - 1);
                self.handle_motion();
            }
            InputEvent::Position { x, y } => {
                let scale = |value: u16, size: i32| {
                    (i64::from(value) * i64::from(size - 1) / 65_535) as i32
                };
                self.position = (scale(x, area.width), scale(y, area.height));
                self.handle_motion();
            }
            InputEvent::Button { button, pressed: true } => self.handle_press(button),
            InputEvent::Button { button, pressed: false } => self.handle_release(button),
            InputEvent::Wheel { steps } => {
                if let Some(id) = self.over {
                    self.send_pointer(id, PointerAction::Wheel(steps));
                }
            }
            InputEvent::Key { pressed: true, key: Some(key), modifiers, .. } => {
                self.handle_key(key, modifiers);
            }
            InputEvent::Key { .. } => {}
        }
    }

    fn send_pointer(&mut self, id: WindowId, action: PointerAction) {
        let Some(window) = self.manager.find(id) else { return };
        let content = self.manager.content(window.frame);
        let (x, y) = (self.position.0 - content.x, self.position.1 - content.y);
        if let Some(client) = self.client(id) {
            client.send(&Event::Pointer { x, y, action });
        }
    }

    fn handle_motion(&mut self) {
        let (x, y) = self.position;
        if let Some(menu) = &mut self.menu {
            if menu.motion(x, y) {
                self.damage.add(menu.area);
            }
            return;
        }
        self.manager.motion(x, y);
        let over = self.held.or_else(|| match self.manager.at(x, y) {
            Some((id, Part::Content)) if !self.manager.is_dragging() => Some(id),
            _ => None,
        });
        if over != self.over {
            if let Some(old) = self.over {
                self.send_pointer(old, PointerAction::Leave);
            }
            self.over = over;
        }
        if let Some(id) = over {
            self.send_pointer(id, PointerAction::Move);
        }
    }

    fn handle_press(&mut self, button: u8) {
        let (x, y) = self.position;
        if let Some(menu) = &self.menu {
            if !menu.area.contains(x, y) {
                self.close_menu();
            }
            return;
        }
        if button != 0 {
            match self.manager.at(x, y) {
                Some((id, Part::Content)) => {
                    self.manager.raise(id);
                    self.held = Some(id);
                    self.send_pointer(id, PointerAction::Press(button));
                }
                None if button == 1 => self.open_menu(),
                _ => {}
            }
            return;
        }
        match self.manager.press(x, y, time()) {
            Outcome::Content(id) => {
                self.held = Some(id);
                self.send_pointer(id, PointerAction::Press(button));
            }
            Outcome::Desktop => self.open_menu(),
            Outcome::Nothing | Outcome::Close(_) => {}
        }
    }

    fn handle_release(&mut self, button: u8) {
        let (x, y) = self.position;
        if self.menu.is_some() {
            return self.use_menu();
        }
        if let Some(id) = self.held.take() {
            self.send_pointer(id, PointerAction::Release(button));
        }
        if button == 0
            && let Outcome::Close(id) = self.manager.release(x, y)
        {
            self.ask_to_close(id);
        }
        self.handle_motion();
    }

    fn handle_key(&mut self, key: Key, modifiers: Modifiers) {
        if let Some(menu) = &mut self.menu {
            match key {
                Key::Up | Key::Down => {
                    menu.step(key == Key::Up);
                    self.damage.add(menu.area);
                }
                Key::Enter => self.use_menu(),
                Key::Escape | Key::Function(10) => self.close_menu(),
                _ => {}
            }
            return;
        }
        let active = self.manager.active();
        // The logo key belongs to the host in most virtual machines, so Ctrl and
        // Alt together do the same.
        let arrange = modifiers.system || modifiers.control && modifiers.alt;
        match (key, active) {
            (Key::Function(10), _) => self.open_menu(),
            (Key::Tab, _) if modifiers.alt => self.manager.switch(),
            (Key::Function(4), Some(id)) if modifiers.alt => self.ask_to_close(id),
            (Key::Left, Some(id)) if arrange => self.manager.arrange(id, Some(Place::Left)),
            (Key::Right, Some(id)) if arrange => self.manager.arrange(id, Some(Place::Right)),
            (Key::Up, Some(id)) if arrange => self.manager.arrange(id, Some(Place::Full)),
            (Key::Down, Some(id)) if arrange => {
                if self.manager.find(id).is_some_and(|window| window.place.is_some()) {
                    self.manager.arrange(id, None);
                } else {
                    self.manager.minimize(id);
                }
            }
            (key, Some(id)) => {
                if let Some(client) = self.client(id) {
                    client.send(&Event::Key { key, modifiers });
                }
            }
            (_, None) => {}
        }
    }

    fn ask_to_close(&mut self, id: WindowId) {
        if let Some(client) = self.client(id)
            && !client.send(&Event::Close)
        {
            // It does not listen any more, so take the window away.
            client.is_gone = true;
        }
    }

    fn open_menu(&mut self) {
        let windows = self.manager.windows().iter().rev().filter_map(|window| {
            let client = self.clients.iter().find(|client| client.window == Some(window.id))?;
            Some((client.title.clone(), window.id))
        });
        let menu = Menu::new(windows.collect(), self.position, self.area(), self.style.scale);
        self.damage.add(self.menu_area(&menu));
        self.menu = Some(menu);
    }

    fn menu_area(&self, menu: &Menu) -> Rect {
        self.style.shadow.area(menu.area.moved(0, 4 * self.style.scale)).union(menu.area)
    }

    fn close_menu(&mut self) {
        if let Some(menu) = self.menu.take() {
            self.damage.add(self.menu_area(&menu));
        }
    }

    /// Does what is chosen in the menu, if anything is.
    fn use_menu(&mut self) {
        if let Some(choice) = self.menu.as_ref().and_then(Menu::choice) {
            self.close_menu();
            self.choose(choice);
        }
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Start(name) => self.start(name),
            Choice::Show(id) => self.manager.raise(id),
            Choice::Leave => {
                self.is_over = true;
                self.clients.iter_mut().for_each(|client| _ = client.send(&Event::Close));
            }
        }
    }

    // Pictures.

    /// Finds out what looks different now and tells programs about new sizes.
    fn follow_changes(&mut self) {
        let active = self.manager.active();
        let hovered = self.manager.hovered();
        let mut now = Vec::new();
        for window in self.manager.windows() {
            let client = self.clients.iter_mut().find(|c| c.window == Some(window.id));
            let Some(client) = client else { continue };
            let is_active = active == Some(window.id);
            let content = self.manager.content(window.frame);
            let told = (content.width, content.height, is_active);
            if client.told != Some(told) {
                let (width, height, active) = told;
                let event = Event::Configure { width, height, scale: self.style.scale, active };
                if client.send(&event) {
                    client.told = Some(told);
                }
            }
            if !window.minimized && client.buffer.is_some() {
                now.push(Drawn {
                    id: window.id,
                    frame: window.frame,
                    is_placed: window.place.is_some(),
                    is_active,
                    hovered: hovered.filter(|(id, _)| *id == window.id).map(|(_, part)| part),
                    title: client.title.clone(),
                });
            }
        }
        if now != self.drawn {
            let changed = now
                .iter()
                .enumerate()
                .filter(|(index, new)| self.drawn.get(*index) != Some(new))
                .map(|(_, new)| new);
            let gone = self
                .drawn
                .iter()
                .enumerate()
                .filter(|(index, old)| now.get(*index) != Some(old))
                .map(|(_, old)| old);
            for window in changed.chain(gone) {
                self.damage.add(self.style.area(window.frame, window.is_placed));
            }
            self.drawn = now;
        }

        let preview = self.manager.preview();
        if preview != self.preview {
            [self.preview, preview].into_iter().flatten().for_each(|area| self.damage.add(area));
            self.preview = preview;
        }

        let shape = self.pointer_shape();
        if shape != self.pointer.shape {
            self.pointer = Pointer::new(shape, self.style.scale);
        }
        let area = self.pointer.area(self.position.0, self.position.1);
        if area != self.drawn_position {
            self.damage.add(self.drawn_position);
            self.damage.add(area);
            self.drawn_position = area;
        }
    }

    fn pointer_shape(&self) -> Shape {
        if self.menu.is_some() {
            return Shape::Arrow;
        }
        if let Some(sides) = self.manager.grabbed_sides() {
            return sides.into();
        }
        let client = self.clients.iter().find(|c| self.over.is_some() && c.window == self.over);
        client.map_or(Shape::Arrow, |client| client.cursor.into())
    }

    fn draw(&mut self) {
        let start = time();
        let area = self.area();
        let damage = self.damage.take();
        for part in damage.parts() {
            let part = part.intersect(area);
            if !part.is_empty() {
                self.draw_part(part);
                self.show_part(part);
            }
        }
        for client in self.clients.iter_mut().filter(|client| client.wants_frame) {
            client.wants_frame = !client.send(&Event::Frame);
        }
        let took = time() - start;
        self.pictures += 1;
        self.total_time += took;
        self.longest = self.longest.max(took);
    }

    fn draw_part(&mut self, part: Rect) {
        let (width, height) = (self.screen.info.width, self.screen.info.height);
        let Some(mut surface) = Surface::new(&mut self.picture, width, height) else { return };
        surface.set_clip(part);
        // Start with the highest window that hides everything below it.
        let first = self.drawn.iter().rposition(|window| {
            self.style.solid(window.frame, window.is_placed).contains_rect(part)
        });
        if first.is_none() {
            self.background.draw(&mut surface, &mut self.fonts);
        }
        for window in &self.drawn[first.unwrap_or(0)..] {
            let touches = self.style.area(window.frame, window.is_placed).intersect(part);
            let client = self.clients.iter().find(|client| client.window == Some(window.id));
            let Some(buffer) = client.and_then(|client| client.buffer.as_ref()) else { continue };
            if touches.is_empty() {
                continue;
            }
            let look = Look {
                frame: window.frame,
                content: self.manager.content(window.frame),
                is_placed: window.is_placed,
                is_active: window.is_active,
                hovered: window.hovered,
                title: &window.title,
                buffer,
            };
            self.style.draw(&look, &mut surface, &mut self.fonts);
        }
        if let Some(preview) = self.preview {
            let s = self.style.scale;
            let area = preview.inset(8 * s);
            surface.tint(area.inset(2 * s), palette::ELECTRIC_PURPLE, 36);
            surface.outline(area, 8 * s, 2 * s, palette::ELECTRIC_PURPLE);
        }
        if let Some(menu) = &self.menu {
            menu.draw(&mut surface, &mut self.fonts, &self.style.shadow);
        }
        self.pointer.draw(&mut surface, self.position.0, self.position.1);
    }

    /// Copies a part of the picture to the screen.
    fn show_part(&self, part: Rect) {
        let width = self.screen.info.width as usize;
        for y in part.y as usize..part.bottom() as usize {
            let start = y * width + part.x as usize;
            let row = &self.picture[start..start + part.width as usize];
            self.screen.show(part.x as usize, y, row);
        }
    }
}
