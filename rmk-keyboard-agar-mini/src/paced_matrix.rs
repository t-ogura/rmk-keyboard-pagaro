//! The key matrix, scanned once a millisecond, for the builds with a screen.
//!
//! Why not RMK's `Matrix`: its scan never sleeps. It waits "1 us" on a timer
//! after selecting each row and starts the next scan at once, and as it runs
//! inside the one big `run_all!` task, each of those waits polls every other
//! part of the keyboard too. Core 0 is then busy all the time (measured on
//! the board 2026-12-06: of 2048 samples of core 0, 21 were in the executor's
//! idle wait). That costs nothing in a keyboard without a screen. With one it
//! does: both cores fetch their code through the same port (the cache in
//! front of the flash), a miss of one makes the other wait, and the screen's
//! frame took 576 ms with core 0 running and 122 ms with core 0 parked.
//!
//! This scan does the same work as RMK's (same order, same debouncer, same
//! events), with two differences:
//! - one pass over the rows without giving up the CPU, then 1 ms of sleep
//!   (a task of its own, so that waking it polls nothing else);
//! - the waits between the rows are short loops in RAM, sized as QMK sizes
//!   them: a moment after selecting a row, and 30 us after releasing a row in
//!   which a key was down, for that column to be pulled high again (only the
//!   pad's weak pull-up does that).
//!
//! A key change is seen at most 1 ms later than it could be; the debounce
//! time on top of that is RMK's, unchanged (it is measured in milliseconds,
//! not in scans).
//!
//! NOT YET TYPED ON: the scan timing is new. To be tried on the board with
//! every key, and with several keys of one column held.

use embassy_rp::gpio::{Input, Output};
use embassy_time::{Duration, Timer};
use rmk::core_traits::Runnable;
use rmk::debounce::default_debouncer::DefaultDebouncer;
use rmk::debounce::{DebounceState, DebouncerTrait};
use rmk::event::{KeyboardEvent, publish_event_async};
use rmk::input_device::InputDevice;
use rmk::input_device::rotary_encoder::{ResolutionPhase, RotaryEncoder};
use rmk::matrix::KeyState;

use crate::keymap::{COL, ROW};

/// Time between two scans of the whole matrix.
const SCAN_INTERVAL: Duration = Duration::from_millis(1);
/// Turns of `settle` after a row is selected, before its columns are read:
/// about 1 us (the row is driven, and pulls the column down through the
/// key's diode).
const SELECT_TURNS: u32 = 25;
/// Turns of `settle` after a row with a pressed key is released: about 30 us
/// (QMK's default `MATRIX_IO_DELAY`), for the weak pull-up to raise the
/// column again before the next row is read.
const RELEASE_TURNS: u32 = 750;

/// Wait `turns` times 6 clock cycles (40 ns at 150 MHz; measured on the
/// board, N-85 in the hardware folder's blockers document). In RAM, so that
/// the wait itself asks nothing of the flash.
#[unsafe(link_section = ".data.matrix_settle")]
#[inline(never)]
fn settle(turns: u32) {
    // SAFETY: a counted loop on a register.
    unsafe {
        core::arch::asm!(
            "2:",
            "subs {turns}, #1",
            "bne 2b",
            turns = inout(reg) turns.max(1) => _,
            options(nomem, nostack),
        );
    }
}

/// Rows are the outputs, columns the inputs (the board's diodes: anode on
/// COL, cathode on ROW). Both are inverted in the pad (main.rs,
/// `matrix_row` / `matrix_col`): "high" here is a selected row, a pressed key.
pub struct PacedMatrix {
    rows: [Output<'static>; ROW],
    cols: [Input<'static>; COL],
    debouncer: DefaultDebouncer<ROW, COL>,
    /// As in RMK's `Matrix`: by column, then row.
    key_states: [[KeyState; ROW]; COL],
    /// Where the scan goes on after it returned an event: (row, column).
    scan_pos: (usize, usize),
}

impl PacedMatrix {
    pub fn new(rows: [Output<'static>; ROW], cols: [Input<'static>; COL]) -> Self {
        Self {
            rows,
            cols,
            debouncer: DefaultDebouncer::new(),
            key_states: [[KeyState::new(); ROW]; COL],
            scan_pos: (0, 0),
        }
    }
}

impl InputDevice for PacedMatrix {
    type Event = KeyboardEvent;

    async fn read_event(&mut self) -> KeyboardEvent {
        loop {
            let (row_start, col_start) = self.scan_pos;
            for row in row_start..ROW {
                self.rows[row].set_high();
                settle(SELECT_TURNS);
                let mut active = [false; COL];
                let mut any = false;
                for (col, pin) in self.cols.iter().enumerate() {
                    active[col] = pin.is_high();
                    any |= active[col];
                }
                self.rows[row].set_low();
                if any {
                    settle(RELEASE_TURNS);
                }

                let first = if row == row_start { col_start } else { 0 };
                for col in first..COL {
                    let state = self.debouncer.detect_change_with_debounce(row, col, active[col], &self.key_states[col][row]);
                    if let DebounceState::Debounced = state {
                        self.key_states[col][row].toggle_pressed();
                        // Go on from this key: the rest of its row is looked
                        // at again when the next event is asked for.
                        self.scan_pos = (row, col);
                        return KeyboardEvent::key(row as u8, col as u8, self.key_states[col][row].pressed);
                    }
                }
            }
            self.scan_pos = (0, 0);
            Timer::after(SCAN_INTERVAL).await;
        }
    }
}

impl Runnable for PacedMatrix {
    async fn run(&mut self) -> ! {
        loop {
            let event = self.read_event().await;
            publish_event_async(event).await;
        }
    }
}

/// RMK's encoder: it looks at its two pins once a millisecond.
pub type Encoder = RotaryEncoder<Input<'static>, Input<'static>, ResolutionPhase>;

/// Everything that is looked at once a millisecond, in one task: waking it
/// polls these three and nothing else. (In `run_all!`, every one of those
/// wake-ups polled the whole keyboard: USB, the processors, the trackball.)
#[embassy_executor::task]
pub async fn task(mut matrix: PacedMatrix, mut left: Encoder, mut center: Encoder) {
    embassy_futures::join::join3(matrix.run(), left.run(), center.run()).await;
}
