//! The ui-lab screen on the PC, run like the firmware's display loop
//! (rmk-keyboard-agar-mini/src/display/ui_lab.rs) and shown in a browser.
//!
//!   cargo run --release --features own-ribbon --example emulator -- --open   # ribbon of src/ribbon.rs
//!   cargo run --release --example emulator -- --open                         # the screen's own ribbon
//!
//! No window library: this program is a small web server on this machine
//! only (127.0.0.1). The page asks for one frame at a time, at the chosen
//! rate. For every request one pass of the firmware's loop runs: Slint draws
//! into the frame buffer, the ribbon is mixed in row by row, and only the
//! changed windows reach the "panel", which is what the page shows.
//!
//! The PC is far faster than the RP2350. The chosen rate shows what that
//! rate looks like; it does not tell which rate the hardware reaches.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[cfg(feature = "own-ribbon")]
use agar_mini_ui_lab::ribbon::{self, Ribbon};
use agar_mini_ui_lab::{Dirty, HEIGHT, KeyboardState, PIXELS, Rgb565Pixel, Touch, Ui, WIDTH};

const OWN_RIBBON: bool = cfg!(feature = "own-ribbon");
/// Two ports, so that both kinds can be open side by side.
const PORT: u16 = if OWN_RIBBON { 4827 } else { 4828 };

static START: OnceLock<Instant> = OnceLock::new();

/// The page's "let time pass" buttons: added to the clock, so that the idle
/// timeouts can be seen without waiting for them.
static SKIPPED_MS: AtomicU64 = AtomicU64::new(0);

fn millis() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + SKIPPED_MS.load(Ordering::Relaxed)
}

#[cfg(feature = "own-ribbon")]
fn windows(slint: Option<Dirty>, ribbon: Option<Dirty>) -> [Option<Dirty>; 2] {
    ribbon::windows(slint, ribbon)
}
#[cfg(not(feature = "own-ribbon"))]
fn windows(slint: Option<Dirty>, _ribbon: Option<Dirty>) -> [Option<Dirty>; 2] {
    [slint, None]
}

/// The emulator's stand-in for the keyboard's storage: its slots, one
/// after the other, each with its length first. Deleting the file gives the
/// screen its defaults back.
const SETTINGS_FILE: &str = "target/emulator-settings.bin";

fn read_stored() -> agar_mini_ui_lab::saved::Stored {
    // Slot after slot: its length, then its bytes.
    let bytes = std::fs::read(SETTINGS_FILE).unwrap_or_default();
    let mut stored = agar_mini_ui_lab::saved::Stored::default();
    let mut rest = &bytes[..];
    for slot in 0..agar_mini_ui_lab::saved::SLOTS {
        let Some((&length, after)) = rest.split_first() else { break };
        let Some(held) = after.get(..length as usize) else { break };
        stored.set(slot, held);
        rest = &after[length as usize..];
    }
    stored
}

fn write_stored(stored: &agar_mini_ui_lab::saved::Stored) {
    let mut bytes = Vec::new();
    for slot in 0..agar_mini_ui_lab::saved::SLOTS {
        bytes.push(stored.slot(slot).len() as u8);
        bytes.extend_from_slice(stored.slot(slot));
    }
    let _ = std::fs::write(SETTINGS_FILE, bytes);
}

struct Emulator<'a> {
    ui: Ui,
    #[cfg(feature = "own-ribbon")]
    ribbon: Ribbon<'a>,
    #[cfg(not(feature = "own-ribbon"))]
    _no_ribbon: core::marker::PhantomData<&'a ()>,
    /// Slint's frame buffer, as in the firmware.
    frame: Vec<Rgb565Pixel>,
    /// What the panel shows, as RGBA for the page. Only sent windows change it.
    panel: Vec<u8>,
    state: KeyboardState,
    strands: u8,
    /// Share of the screen sent in the last frame, in percent.
    sent_percent: u32,
    /// The panel's brightness (0 = off), as the firmware would set it.
    light: u8,
    /// Show what the firmware shows when the screen cannot start.
    notice: bool,
    /// The panel lost its picture (to the notice): send the whole frame once.
    resend: bool,
    /// What was last written to `SETTINGS_FILE`.
    stored: agar_mini_ui_lab::saved::Stored,
    /// The key LEDs' clock, kept as the firmware's LED task keeps it.
    led_phase: f32,
    /// The side LEDs' and the trackball's, while they have an effect of their own.
    side_phase: f32,
    ball_phase: f32,
    led_ticked: u64,
    /// The keys pressed on the page a moment ago, for the reactive effect.
    presses: agar_mini_led::Presses,
}

impl Emulator<'_> {
    /// One pass of the firmware's loop.
    fn frame(&mut self) {
        // The firmware waits a few seconds after the last change; a file
        // does not wear out.
        let stored = agar_mini_ui_lab::saved::encode(&self.ui.settings());
        if stored != self.stored {
            write_stored(&stored);
            self.stored = stored;
        }
        if self.notice {
            // As the firmware does it: no Slint, row by row.
            let mut row = [0u8; WIDTH * 2];
            for y in 0..HEIGHT {
                agar_mini_ui_lab::notice::row(&agar_mini_ui_lab::notice::NO_PSRAM, y, &mut row);
                let shown = &mut self.panel[y * WIDTH * 4..];
                for (bytes, rgba) in row.chunks_exact(2).zip(shown.chunks_exact_mut(4)) {
                    let v = u16::from_be_bytes([bytes[0], bytes[1]]);
                    let (r, g, b) = ((v >> 11) & 0x1F, (v >> 5) & 0x3F, v & 0x1F);
                    rgba.copy_from_slice(&[(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8, 255]);
                }
            }
            self.light = 64;
            self.sent_percent = 100;
            return;
        }
        self.light = self.ui.panel_level();
        if self.ui.asleep() {
            // The firmware does not draw while the panel is off.
            self.sent_percent = 0;
            return;
        }
        let from_slint = self.ui.draw(&mut self.frame);
        let from_slint = if core::mem::take(&mut self.resend) {
            Some(Dirty { x: 0, y: 0, width: WIDTH as u16, height: HEIGHT as u16 })
        } else {
            from_slint
        };
        #[cfg(feature = "own-ribbon")]
        let from_ribbon = {
            let look = self.ui.ribbon_look(millis(), self.strands);
            self.ribbon.update(&look)
        };
        #[cfg(not(feature = "own-ribbon"))]
        let from_ribbon = None;

        let mut row = [0u8; WIDTH * 2];
        let mut sent = 0;
        for dirty in windows(from_slint, from_ribbon).into_iter().flatten() {
            let x0 = dirty.x as usize & !1;
            let x1 = ((dirty.x + dirty.width - 1) as usize | 1).min(WIDTH - 1);
            let y0 = dirty.y as usize & !1;
            let y1 = ((dirty.y + dirty.height - 1) as usize | 1).min(HEIGHT - 1);
            for y in y0..=y1 {
                let pixels = &self.frame[y * WIDTH + x0..=y * WIDTH + x1];
                let out = &mut row[..pixels.len() * 2];
                #[cfg(feature = "own-ribbon")]
                self.ribbon.compose_row(y, x0, pixels, out);
                #[cfg(not(feature = "own-ribbon"))]
                for (px, bytes) in pixels.iter().zip(out.chunks_exact_mut(2)) {
                    bytes.copy_from_slice(&px.0.to_be_bytes());
                }
                let shown = &mut self.panel[(y * WIDTH + x0) * 4..];
                for (bytes, rgba) in out.chunks_exact(2).zip(shown.chunks_exact_mut(4)) {
                    let v = u16::from_be_bytes([bytes[0], bytes[1]]);
                    let (r, g, b) = ((v >> 11) & 0x1F, (v >> 5) & 0x3F, v & 0x1F);
                    rgba.copy_from_slice(&[(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8, 255]);
                }
            }
            sent += (x1 - x0 + 1) * (y1 - y0 + 1);
        }
        self.sent_percent = (sent * 100 / PIXELS) as u32;
    }

    /// What the firmware would send to the key LEDs, in chain order, and
    /// then the trackball's, as "rrggbb,...". Brightness is
    /// applied as a plain factor: the firmware's current limit is not
    /// reproduced (it would make everything on the page nearly black).
    fn leds(&mut self) -> String {
        let set = self.ui.settings();
        let led = |light: agar_mini_ui_lab::LedLight| agar_mini_led::Settings {
            effect: light.effect,
            palette: light.palette,
            tint: light.rgb,
            brightness: light.brightness,
            speed: light.speed,
            flow: light.flow,
            tint_from: light.tint_from,
        }
        .now(self.state.layer, self.state.wpm);
        let keys = led(set.keys());
        let side = if set.side.own { led(set.side.light) } else { keys };
        let ball = if set.ball.own { led(set.ball.light) } else { keys };
        let now = millis();
        let elapsed = (now - self.led_ticked) as u32;
        self.led_ticked = now;
        self.presses.tick(elapsed, keys.speed);
        let tick = |phase: &mut f32, settings: &agar_mini_led::Settings| {
            if settings.animated() {
                *phase = agar_mini_led::advance(*phase, settings.speed, elapsed);
            }
        };
        tick(&mut self.led_phase, &keys);
        tick(&mut self.side_phase, &side);
        tick(&mut self.ball_phase, &ball);
        let side_phase = if set.side.own { self.side_phase } else { self.led_phase };
        let ball_phase = if set.ball.own { self.ball_phase } else { self.led_phase };

        let mut frame = [(0, 0, 0); agar_mini_led::KEY_LED_COUNT];
        let mut fullest = frame;
        let brightness =
            agar_mini_led::frame_zones((&keys, self.led_phase), (&side, side_phase), &self.presses, &mut frame, &mut fullest);
        let ball_colour = agar_mini_led::light(&ball, agar_mini_led::trackball_place(), None, ball_phase, &self.presses);
        let ball_brightness = if ball.dark() { 0 } else { ball.brightness };
        let colours: Vec<String> = frame
            .iter()
            .map(|&colour| (colour, brightness))
            .chain([(ball_colour, ball_brightness)])
            .map(|((r, g, b), brightness)| {
                let dim = |v: u8| v as u32 * brightness as u32 / 100;
                format!("{:02x}{:02x}{:02x}", dim(r), dim(g), dim(b))
            })
            .collect();
        colours.join(",")
    }

    /// `/do?...`: what the buttons and the pointer on the page send.
    fn act(&mut self, query: &str) {
        let value = |name: &str| {
            query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('=')).and_then(|v| v.parse::<i32>().ok())
        };
        let at = || (value("x").unwrap_or(0).clamp(0, 479) as u16, value("y").unwrap_or(0).clamp(0, 479) as u16);
        match query.split('&').next().unwrap_or("") {
            "down" => self.ui.touch(Touch::Down { x: at().0, y: at().1 }),
            "move" => self.ui.touch(Touch::Move { x: at().0, y: at().1 }),
            "up" => self.ui.touch(Touch::Up { x: at().0, y: at().1 }),
            "layer" => {
                self.state.layer = value("v").unwrap_or(0).clamp(0, 7) as u8;
                self.ui.set_state(self.state);
            }
            "caps" => {
                self.state.caps_lock = !self.state.caps_lock;
                self.ui.set_state(self.state);
            }
            action @ ("ctrl" | "shift" | "alt" | "gui") => {
                let held = match action {
                    "ctrl" => &mut self.state.ctrl,
                    "shift" => &mut self.state.shift,
                    "alt" => &mut self.state.alt,
                    _ => &mut self.state.gui,
                };
                *held = !*held;
                self.ui.set_state(self.state);
            }
            "wpm" => {
                self.state.wpm = value("v").unwrap_or(0).clamp(0, 999) as u16;
                self.ui.set_state(self.state);
            }
            "clock" => self.ui.set_clock(if value("v") == Some(1) { "10:24" } else { "" }),
            "notice" => {
                self.notice = !self.notice;
                // Back to the screen: everything has to be sent again.
                self.resend = !self.notice;
            }
            "skip" => {
                SKIPPED_MS.fetch_add(value("v").unwrap_or(0).max(0) as u64 * 1000, Ordering::Relaxed);
            }
            "ball" => self.ui.trackball_moved(value("dx").unwrap_or(0) as i16, value("dy").unwrap_or(0) as i16),
            "encoder-left" => self.ui.left_encoder_turned(value("v").unwrap_or(1).clamp(-1, 1) as i8),
            "encoder" => self.ui.encoder_turned(value("v").unwrap_or(1).clamp(-1, 1) as i8),
            "motion" => self.ui.set_motion(value("v").unwrap_or(1) != 0),
            "theme" => self.ui.set_theme(value("v").unwrap_or(0).clamp(0, 1) as u8),
            "palette" => self.ui.set_palette(value("v").unwrap_or(0).clamp(0, 5) as u8),
            "flow" => self.ui.set_flow(value("v").unwrap_or(0).clamp(0, 3) as u8),
            // A key went down: `v` is its LED's number in the chain.
            "key" => {
                if let Some(&(row, column)) = agar_mini_led::CHAIN.get(value("v").unwrap_or(-1) as usize) {
                    self.presses.press(row, column);
                    self.ui.activity();
                }
            }
            "strands" => self.strands = if value("v") == Some(11) { 11 } else { 22 },
            _ => {}
        }
    }
}

fn respond(stream: &mut TcpStream, kind: &str, extra: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n{extra}\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body));
}

fn main() {
    let mut coverage = vec![0u8; if OWN_RIBBON { WIDTH * 360 } else { 0 }];
    let _ = &mut coverage;
    let mut ui = Ui::new(millis);
    let state = KeyboardState { layer: 2, ..Default::default() };
    ui.set_state(state);
    // What was set the last time the emulator ran, as the firmware reads
    // its storage at start-up.
    let restored = agar_mini_ui_lab::saved::decode(&read_stored(), ui.settings());
    ui.apply(&restored);
    let stored = agar_mini_ui_lab::saved::encode(&ui.settings());
    let mut emulator = Emulator {
        ui,
        #[cfg(feature = "own-ribbon")]
        ribbon: Ribbon::new(&mut coverage),
        #[cfg(not(feature = "own-ribbon"))]
        _no_ribbon: core::marker::PhantomData,
        frame: vec![Rgb565Pixel(0); PIXELS],
        panel: vec![0; PIXELS * 4],
        state,
        strands: 22,
        sent_percent: 0,
        light: 0,
        notice: false,
        resend: false,
        stored,
        led_phase: 0.0,
        side_phase: 0.0,
        ball_phase: 0.0,
        led_ticked: 0,
        presses: agar_mini_led::Presses::new(),
    };

    let listener = TcpListener::bind(("127.0.0.1", PORT)).unwrap_or_else(|e| {
        eprintln!("port {PORT} is taken ({e}). Is the emulator already running?");
        std::process::exit(1);
    });
    let url = format!("http://localhost:{PORT}/");
    println!("Agar Mini screen emulator: open {url}   (Ctrl+C here to stop)");
    if std::env::args().any(|a| a == "--open") {
        // From WSL: let Windows open its browser.
        let _ = std::process::Command::new("/mnt/c/Windows/System32/cmd.exe").args(["/c", "start", &url]).spawn();
    }

    let page = include_str!("emulator.html")
        .replace("__OWN__", if OWN_RIBBON { "true" } else { "false" })
        .replace("__FPS__", if OWN_RIBBON { "15" } else { "3" });
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut request = [0u8; 2048];
        let mut length = 0;
        while length < request.len() && !request[..length].windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut request[length..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => length += n,
            }
        }
        let text = String::from_utf8_lossy(&request[..length]);
        let target = text.split_whitespace().nth(1).unwrap_or("/");
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        match path {
            "/" => respond(&mut stream, "text/html; charset=utf-8", "", page.as_bytes()),
            "/frame" => {
                emulator.frame();
                let full = emulator.ui.settings().screen_brightness as u32 * 255 / 100;
                let leds = emulator.leds();
                let extra = format!(
                    "X-Sent-Percent: {}\r\nX-Light: {}\r\nX-Light-Full: {}\r\nX-Leds: {}\r\n",
                    emulator.sent_percent,
                    emulator.light,
                    full,
                    leds
                );
                respond(&mut stream, "application/octet-stream", &extra, &emulator.panel);
            }
            // Where the LEDs are on the board, in mm, in the order of X-Leds.
            "/places" => {
                let places: Vec<String> = (0..agar_mini_led::KEY_LED_COUNT)
                    .filter_map(agar_mini_led::place_mm)
                    .chain([agar_mini_led::TRACKBALL_MM])
                    .map(|(x, y)| format!("{x},{y}"))
                    .collect();
                respond(&mut stream, "text/plain", "", places.join(";").as_bytes());
            }
            "/do" => {
                emulator.act(query);
                respond(&mut stream, "text/plain", "", b"ok");
            }
            _ => respond(&mut stream, "text/plain", "", b""),
        }
    }
}
