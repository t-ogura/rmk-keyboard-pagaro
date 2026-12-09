//! Screen UI of the Agar Mini keyboard, written with Slint.
//!
//! This crate knows nothing about the hardware. The firmware (core 1)
//! - calls [`Ui::new`] once, giving it a clock,
//! - pushes keyboard state with [`Ui::set_state`] and touch with [`Ui::touch`],
//! - calls [`Ui::draw`] in a loop, handing it something that accepts pixel
//!   lines (the CO5300 driver), and sleeps for [`Ui::idle_time`] in between.
//!
//! The same crate can later be built for a PC window to work on the screens
//! without the keyboard; nothing here depends on the microcontroller.
//!
//! Needs a global allocator (the firmware provides the heap) and, because of
//! Slint's `unsafe-single-threaded` feature, every call must come from the
//! same core and never from an interrupt.
//!
//! NOT RUN ON HARDWARE.

#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use alloc::rc::Rc;
use core::ops::Range;
use core::time::Duration;

use slint::platform::software_renderer::{LineBufferProvider, MinimalSoftwareWindow, RepaintBufferType, Rgb565Pixel};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, PlatformError};

slint::include_modules!();

pub const WIDTH: usize = 480;
pub const HEIGHT: usize = 480;

/// What the keyboard side knows and the screen shows.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyboardState {
    pub layer: u8,
    pub layer_count: u8,
    pub caps_lock: bool,
    pub num_lock: bool,
    pub wpm: u16,
}

/// Touch, in panel pixels (0..480).
#[derive(Clone, Copy)]
pub enum Touch {
    Down { x: u16, y: u16 },
    Move { x: u16, y: u16 },
    Up { x: u16, y: u16 },
}

/// Receives one frame: `begin_frame`, then exactly [`HEIGHT`] calls of `line`
/// from top to bottom, then `end_frame`.
///
/// A whole frame is sent whenever anything changed. That is the simple form:
/// the CO5300 only takes windows with an even start and an odd end on both
/// axes, so partial updates need the dirty area aligned to pixel pairs first.
/// Left for a later step, when the frame time has been measured.
pub trait FrameSink {
    fn begin_frame(&mut self);
    /// [`WIDTH`] pixels, RGB565, high byte first: `WIDTH * 2` bytes.
    fn line(&mut self, rgb565_be: &[u8]);
    fn end_frame(&mut self);
}

struct UiPlatform {
    window: Rc<MinimalSoftwareWindow>,
    millis: fn() -> u64,
}

impl Platform for UiPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        Duration::from_millis((self.millis)())
    }
}

pub struct Ui {
    window: Rc<MinimalSoftwareWindow>,
    main: MainWindow,
    state: KeyboardState,
    line: Box<[Rgb565Pixel; WIDTH]>,
    bytes: Box<[u8; WIDTH * 2]>,
}

impl Ui {
    /// `millis`: milliseconds since boot, monotonic.
    /// `on_leds_toggled`: called when the LED switch on the screen is touched.
    pub fn new(millis: fn() -> u64, on_leds_toggled: fn(bool)) -> Self {
        // NewBuffer: every draw repaints the whole window (see `FrameSink`).
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(UiPlatform {
            window: window.clone(),
            millis,
        }))
        .expect("the Slint platform is set once");
        window.set_size(PhysicalSize::new(WIDTH as u32, HEIGHT as u32));

        let main = MainWindow::new().expect("MainWindow");
        main.on_leds_toggled(move |on| on_leds_toggled(on));
        main.show().expect("show");

        Self {
            window,
            main,
            state: KeyboardState::default(),
            line: Box::new([Rgb565Pixel(0); WIDTH]),
            bytes: Box::new([0; WIDTH * 2]),
        }
    }

    pub fn set_state(&mut self, state: KeyboardState) {
        if state == self.state {
            return;
        }
        self.state = state;
        self.main.set_layer(state.layer as i32);
        self.main.set_layer_count(state.layer_count.max(1) as i32);
        self.main.set_caps_lock(state.caps_lock);
        self.main.set_num_lock(state.num_lock);
        self.main.set_wpm(state.wpm as i32);
    }

    pub fn set_leds_on(&mut self, on: bool) {
        self.main.set_leds_on(on);
    }

    pub fn touch(&mut self, touch: Touch) {
        let at = |x: u16, y: u16| LogicalPosition::new(x as f32, y as f32);
        let button = PointerEventButton::Left;
        match touch {
            Touch::Down { x, y } => self.dispatch(WindowEvent::PointerPressed { position: at(x, y), button }),
            Touch::Move { x, y } => self.dispatch(WindowEvent::PointerMoved { position: at(x, y) }),
            Touch::Up { x, y } => {
                self.dispatch(WindowEvent::PointerReleased { position: at(x, y), button });
                // A finger that lifts is gone; a mouse would still hover.
                self.dispatch(WindowEvent::PointerExited);
            }
        }
    }

    fn dispatch(&self, event: WindowEvent) {
        let _ = self.window.dispatch_event_with_result(event);
    }

    /// Advance animations and, if anything changed, send one frame.
    /// Returns true when a frame was sent.
    pub fn draw(&mut self, sink: &mut impl FrameSink) -> bool {
        slint::platform::update_timers_and_animations();
        let line = &mut *self.line;
        let bytes = &mut *self.bytes;
        self.window.draw_if_needed(|renderer| {
            sink.begin_frame();
            renderer.render_by_line(LineSender { sink: &mut *sink, line, bytes });
            sink.end_frame();
        })
    }

    /// How long the caller may sleep before the next `draw`: `None` = until
    /// new state or touch arrives; zero = an animation is running.
    pub fn idle_time(&self) -> Option<Duration> {
        if self.window.has_active_animations() {
            return Some(Duration::ZERO);
        }
        slint::platform::duration_until_next_timer_update()
    }
}

struct LineSender<'a, S: FrameSink> {
    sink: &'a mut S,
    line: &'a mut [Rgb565Pixel; WIDTH],
    bytes: &'a mut [u8; WIDTH * 2],
}

impl<S: FrameSink> LineBufferProvider for LineSender<'_, S> {
    type TargetPixel = Rgb565Pixel;

    fn process_line(&mut self, _line: usize, range: Range<usize>, render_fn: impl FnOnce(&mut [Rgb565Pixel])) {
        // With `RepaintBufferType::NewBuffer` the range is the full width. If
        // it ever is not, the rest of the line is sent as black rather than
        // as whatever the previous line left in the buffer.
        if range.len() != WIDTH {
            self.line.fill(Rgb565Pixel(0));
        }
        render_fn(&mut self.line[range]);
        for (px, out) in self.line.iter().zip(self.bytes.chunks_exact_mut(2)) {
            out.copy_from_slice(&px.0.to_be_bytes());
        }
        self.sink.line(&self.bytes[..]);
    }
}
