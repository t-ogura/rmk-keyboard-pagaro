//! The screen's settings outlive a power cycle: read from RMK's storage at
//! start-up and written back a few seconds after the last change.
//!
//! The screen lives on core 1; RMK's storage is reached from core 0 only. So
//! core 0 runs [`task`], and the two sides hand each other plain bytes.
//!
//! RMK erases its whole storage, these slots included, when a firmware with
//! another feature list is written (see `usb-log` in Cargo.toml).
//!
//! NOT RUN ON HARDWARE.

use core::cell::Cell;

use agar_mini_ui_lab::saved::{SLOTS, Stored};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::Timer;
use rmk::storage::{read_user_data, store_user_data};

static READ: Mutex<CriticalSectionRawMutex, Cell<Option<Stored>>> = Mutex::new(Cell::new(None));
static TO_WRITE: Mutex<CriticalSectionRawMutex, Cell<Option<Stored>>> = Mutex::new(Cell::new(None));
static WRITE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// For the screen: what storage held at start-up, once, when it has been read.
pub fn take_read() -> Option<Stored> {
    READ.lock(|cell| cell.take())
}

/// For the screen: store this. Only the last one asked for is written.
pub fn write(stored: Stored) {
    TO_WRITE.lock(|cell| cell.set(Some(stored)));
    WRITE.signal(());
}

#[embassy_executor::task]
pub async fn task() {
    // Reads are answered by RMK's storage task, which starts with the rest
    // of RMK; a read asked before that simply waits for it.
    Timer::after_millis(200).await;
    // RMK's user slots 0.. are `Stored`'s slots, one to one.
    let mut stored = Stored::default();
    for slot in 0..SLOTS {
        if let Some(bytes) = read_user_data(slot as u8).await {
            stored.set(slot, &bytes);
        }
    }
    info!(
        "settings: read {} + {} + {} + {} + {} bytes from storage",
        stored.slot(0).len(),
        stored.slot(1).len(),
        stored.slot(2).len(),
        stored.slot(3).len(),
        stored.slot(4).len()
    );
    READ.lock(|cell| cell.set(Some(stored)));
    // What storage holds now: a slot that has not changed is not written again.
    let mut written = stored;
    crate::screen_state::CHANGED.signal(());

    loop {
        WRITE.wait().await;
        let Some(stored) = TO_WRITE.lock(|cell| cell.take()) else {
            continue;
        };
        let mut slots = 0;
        for slot in 0..SLOTS {
            if stored.slot(slot) != written.slot(slot) {
                // Cannot fail on length: `Stored` holds at most a slot's worth.
                let _ = store_user_data(slot as u8, stored.slot(slot)).await;
                slots += 1;
            }
        }
        written = stored;
        info!("settings: stored ({} slots)", slots);
    }
}
