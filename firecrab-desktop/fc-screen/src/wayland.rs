mod keys;
mod sway;

use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::process::Child;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{MemfdFlags, memfd_create};
use serde_json::Value;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2, zwp_input_method_v2 as ime,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1 as frame, zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

use crate::picture::{self, Picture, Point};
use crate::server::Screen;
use crate::tools::Input;
use keys::Keys;
use sway::Sway;

struct Buffer {
    file: File,
    object: wl_buffer::WlBuffer,
    size: Point,
    format: wl_shm::Format,
    stride: u32,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.object.destroy();
    }
}

impl Buffer {
    fn read(&self, invert: bool) -> io::Result<Picture> {
        let (w, h) = self.size;
        let row = usize::from(w) * 4;
        let mut pixels = vec![0; row * usize::from(h)];
        if self.stride as usize == row && !invert {
            self.file.read_exact_at(&mut pixels, 0)?;
        } else {
            for (y, line) in pixels.chunks_exact_mut(row).enumerate() {
                let src = if invert { usize::from(h) - y - 1 } else { y };
                self.file
                    .read_exact_at(line, src as u64 * u64::from(self.stride))?;
            }
        }
        if matches!(
            self.format,
            wl_shm::Format::Xbgr8888 | wl_shm::Format::Abgr8888
        ) {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        Ok(Picture {
            size: self.size,
            pixels,
        })
    }
}

#[derive(Default)]
struct Slot {
    frame: Option<frame::ZwlrScreencopyFrameV1>,
    buffer: Option<Buffer>,
    result: Option<io::Result<Picture>>,
    invert: bool,
}

impl Slot {
    fn copy(
        &mut self,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<State>,
        format: wl_shm::Format,
        size: Point,
        stride: u32,
        damage: bool,
    ) -> io::Result<()> {
        let (w, h) = size;
        if !picture::size(size)
            || stride < u32::from(w) * 4
            || stride > 8192
            || !matches!(
                format,
                wl_shm::Format::Argb8888
                    | wl_shm::Format::Xrgb8888
                    | wl_shm::Format::Xbgr8888
                    | wl_shm::Format::Abgr8888
            )
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if self
            .buffer
            .as_ref()
            .is_none_or(|b| b.size != size || b.stride != stride || b.format != format)
        {
            let file = File::from(memfd_create("fc-pixels", MemfdFlags::CLOEXEC)?);
            let bytes = stride * u32::from(h);
            file.set_len(u64::from(bytes))?;
            let pool = shm.create_pool(file.as_fd(), bytes as i32, qh, ());
            let object = pool.create_buffer(0, w.into(), h.into(), stride as i32, format, qh, ());
            pool.destroy();
            self.buffer = Some(Buffer {
                file,
                object,
                size,
                format,
                stride,
            });
        }
        let buf = self.buffer.as_ref().ok_or(io::ErrorKind::InvalidData)?;
        let frame = self.frame.as_ref().ok_or(io::ErrorKind::InvalidData)?;
        if damage {
            frame.copy_with_damage(&buf.object);
        } else {
            frame.copy(&buf.object);
        }
        Ok(())
    }
}

struct State {
    shm: wl_shm::WlShm,
    slots: [Slot; 2],
    serial: u32,
    active: bool,
    sensitive: bool,
}

impl Dispatch<frame::ZwlrScreencopyFrameV1, (usize, bool)> for State {
    fn event(
        state: &mut Self,
        object: &frame::ZwlrScreencopyFrameV1,
        event: frame::Event,
        &(i, damage): &(usize, bool),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let slot = &mut state.slots[i];
        if slot.frame.as_ref() != Some(object) {
            return;
        }
        match event {
            frame::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } if width <= 1920 && height <= 1200 => {
                if let Err(e) = slot.copy(
                    &state.shm,
                    qh,
                    format,
                    (width as u16, height as u16),
                    stride,
                    damage,
                ) {
                    slot.result = Some(Err(e));
                }
            }
            frame::Event::Flags {
                flags: WEnum::Value(flags),
            } => slot.invert = flags.contains(frame::Flags::YInvert),
            frame::Event::Ready { .. } => {
                slot.result = Some(
                    slot.buffer
                        .as_ref()
                        .ok_or(io::Error::from(io::ErrorKind::InvalidData))
                        .and_then(|b| b.read(slot.invert)),
                );
            }
            frame::Event::Buffer { .. } | frame::Event::Failed => {
                slot.result = Some(Err(io::Error::other("The screen could not be copied.")))
            }
            _ => {}
        }
        if slot.result.is_some() {
            object.destroy();
            slot.frame = None;
        }
    }
}

impl Dispatch<ime::ZwpInputMethodV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &ime::ZwpInputMethodV2,
        event: ime::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ime::Event::Activate => {
                state.active = true;
                state.sensitive = true;
            }
            ime::Event::ContentType { hint, purpose } => {
                // text-input-v3 hidden_text, sensitive_data, password and PIN.
                state.sensitive =
                    u32::from(hint) & 0xc0 != 0 || matches!(u32::from(purpose), 8 | 9);
            }
            ime::Event::Deactivate | ime::Event::Unavailable => state.active = false,
            ime::Event::Done => state.serial = state.serial.wrapping_add(1),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State:ignore wl_shm::WlShm);
delegate_noop!(State:ignore wl_shm_pool::WlShmPool);
delegate_noop!(State:ignore wl_buffer::WlBuffer);
delegate_noop!(State:ignore wl_output::WlOutput);
delegate_noop!(State:ignore wl_seat::WlSeat);
delegate_noop!(State:ignore ZwlrScreencopyManagerV1);
delegate_noop!(State:ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(State:ignore ZwlrVirtualPointerV1);
delegate_noop!(State:ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(State:ignore ZwpVirtualKeyboardV1);
delegate_noop!(State:ignore ZwpInputMethodManagerV2);

pub struct Desktop {
    sway: Sway,
    size: Point,
    queue: EventQueue<State>,
    state: State,
    output: wl_output::WlOutput,
    copies: ZwlrScreencopyManagerV1,
    pending: Option<usize>,
    next: usize,
    pointer: ZwlrVirtualPointerV1,
    pressed: Vec<u32>,
    keyboard: Keys,
    ime: Option<ime::ZwpInputMethodV2>,
    start: Instant,
}

impl Desktop {
    pub fn connect(child: &mut Child, size: Point, user: crate::session::User) -> io::Result<Self> {
        let sway = Sway::find(child, user)?;
        let connection = Connection::from_socket(UnixStream::connect(&sway.display)?)
            .map_err(io::Error::other)?;
        let (globals, queue) =
            registry_queue_init::<State>(&connection).map_err(io::Error::other)?;
        let qh = queue.handle();
        let shm = globals.bind(&qh, 1..=1, ()).map_err(io::Error::other)?;
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).map_err(io::Error::other)?;
        let output = globals.bind(&qh, 1..=3, ()).map_err(io::Error::other)?;
        // Version 2 always offers a shared-memory buffer, with no DMA-BUF negotiation.
        let copies = globals.bind(&qh, 2..=2, ()).map_err(io::Error::other)?;
        let pointers: ZwlrVirtualPointerManagerV1 =
            globals.bind(&qh, 1..=2, ()).map_err(io::Error::other)?;
        let pointer = pointers.create_virtual_pointer(Some(&seat), &qh, ());
        let keyboards: ZwpVirtualKeyboardManagerV1 =
            globals.bind(&qh, 1..=1, ()).map_err(io::Error::other)?;
        let keyboard = Keys::new(keyboards.create_virtual_keyboard(&seat, &qh, ()))?;
        let manager: Option<ZwpInputMethodManagerV2> = globals.bind(&qh, 1..=1, ()).ok();
        let ime = manager.map(|m| m.get_input_method(&seat, &qh, ()));
        let state = State {
            shm,
            slots: Default::default(),
            serial: 0,
            active: false,
            sensitive: true,
        };
        let mut screen = Self {
            sway,
            size,
            queue,
            state,
            output,
            copies,
            pending: None,
            next: 0,
            pointer,
            pressed: vec![],
            keyboard,
            ime,
            start: Instant::now(),
        };
        screen
            .queue
            .roundtrip(&mut screen.state)
            .map_err(io::Error::other)?;
        Ok(screen)
    }

    fn pump(&mut self, wait: Duration) -> io::Result<()> {
        self.queue.flush().map_err(io::Error::other)?;
        if let Some(read) = self.queue.prepare_read() {
            let fd = read.connection_fd();
            let mut fds = [PollFd::new(&fd, PollFlags::IN)];
            if poll(&mut fds, Some(&wait.try_into().map_err(io::Error::other)?))? > 0 {
                read.read().map_err(io::Error::other)?;
            }
        }
        self.queue
            .dispatch_pending(&mut self.state)
            .map_err(io::Error::other)?;
        self.queue.flush().map_err(io::Error::other)
    }

    fn request(&mut self, damage: bool) -> usize {
        let i = if self.pending == Some(self.next) {
            1 - self.next
        } else {
            self.next
        };
        self.next = 1 - i;
        let slot = &mut self.state.slots[i];
        slot.invert = false;
        slot.result = None;
        slot.frame =
            Some(
                self.copies
                    .capture_output(0, &self.output, &self.queue.handle(), (i, damage)),
            );
        i
    }

    fn now(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn button(&mut self, b: u32, down: bool) {
        if self.pressed.contains(&b) == down {
            return;
        }
        let state = if down {
            self.pressed.push(b);
            wl_pointer::ButtonState::Pressed
        } else {
            self.pressed.retain(|n| *n != b);
            wl_pointer::ButtonState::Released
        };
        self.pointer.button(self.now(), b, state);
        self.pointer.frame();
    }
}

impl Screen for Desktop {
    fn sensitive(&self) -> bool {
        !self.state.active || self.state.sensitive
    }
    fn size(&self) -> Point {
        self.size
    }

    fn capture(&mut self) -> io::Result<Picture> {
        let i = self.request(false);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            self.pump(Duration::from_millis(50))?;
            if let Some(p) = self.state.slots[i].result.take() {
                return p;
            }
        }
        if let Some(frame) = self.state.slots[i].frame.take() {
            frame.destroy();
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    fn damage(&mut self, on: bool) -> io::Result<Option<Picture>> {
        self.pump(Duration::ZERO)?;
        let mut picture = None;
        if let Some(i) = self.pending
            && let Some(res) = self.state.slots[i].result.take()
        {
            self.pending = None;
            picture = res.ok();
        }
        if on && self.pending.is_none() {
            self.pending = Some(self.request(true));
            self.queue.flush().map_err(io::Error::other)?;
        }
        Ok(picture)
    }

    fn act(&mut self, input: &Input) -> io::Result<()> {
        let now = self.now();
        match *input {
            Input::Move((x, y)) => {
                self.pointer.motion_absolute(
                    now,
                    x.into(),
                    y.into(),
                    self.size.0.into(),
                    self.size.1.into(),
                );
                self.pointer.frame();
            }
            Input::Button(b, down) => self.button(b, down),
            Input::Scroll(dx, dy) => {
                self.pointer.axis_source(wl_pointer::AxisSource::Wheel);
                for (axis, n) in [
                    (wl_pointer::Axis::HorizontalScroll, dx),
                    (wl_pointer::Axis::VerticalScroll, dy),
                ] {
                    if n != 0 {
                        self.pointer.axis_discrete(now, axis, f64::from(n) * 15., n);
                    }
                }
                self.pointer.frame();
            }
            Input::Key(sym, down) => self.keyboard.key(now, sym, down)?,
            Input::Open(ref what) => self.sway.open(what)?,
            Input::Window(id, close) => {
                let op = if close { "kill" } else { "focus" };
                self.sway.command(&format!("[con_id={id}] {op}"))?;
            }
            Input::Size((w, h)) => {
                if let Some(i) = self.pending.take()
                    && let Some(f) = self.state.slots[i].frame.take()
                {
                    f.destroy();
                }
                self.sway
                    .command(&format!("output HEADLESS-1 mode --custom {w}x{h}"))?;
                self.size = (w, h);
            }
            Input::Text(_) => {}
        }
        self.queue.flush().map_err(io::Error::other)
    }

    fn type_some(&mut self, text: &str, paste: bool) -> io::Result<usize> {
        self.pump(Duration::ZERO)?;
        let mode = std::env::var("FC_SCREEN_TEXT").unwrap_or_default();
        // Rapid input-method commits may share a serial and lose a chunk.
        // Type ordinary text as keys. Keep tabs and newlines literal in fields.
        let special = text.find(['\r', '\n', '\t']);
        let commit = mode == "commit" || (mode != "keymap" && (paste || special == Some(0)));
        let n = if let Some(ime) = &self.ime
            && self.state.active
            && commit
        {
            let n = text.char_indices().nth(128).map_or(text.len(), |(i, _)| i);
            ime.commit_string(text[..n].into());
            ime.commit(self.state.serial);
            n
        } else if mode == "commit" {
            return Err(io::Error::other("No text input."));
        } else {
            let end = special.filter(|&i| i > 0).unwrap_or(text.len());
            self.keyboard.type_some(self.now(), &text[..end])?
        };
        self.queue.flush().map_err(io::Error::other)?;
        Ok(n)
    }

    fn opened(&mut self) -> io::Result<bool> {
        self.sway.opened()
    }

    fn release(&mut self) -> io::Result<()> {
        self.sway.cancel_open();
        while let Some(&button) = self.pressed.last() {
            self.button(button, false);
        }
        self.keyboard.release(self.now())?;
        self.queue.flush().map_err(io::Error::other)
    }

    fn windows(&mut self) -> io::Result<Value> {
        self.sway.windows()
    }
}
