//! The time an edit is made at, for undo grouping.
//!
//! The engine groups undo as prosemirror-history does: a change joins the
//! current undo step unless more than the new-group delay (500 ms) passed
//! since the one before it, or it does not touch what that one changed.
//! The engine does not read a clock of its own; it is told the time
//! (the session's clock, [`crate::document::Session`]). In ProseMirror that time is
//! `tr.time`, which a `Transaction` takes from `Date.now()` when it is
//! **created** (`prosemirror-state` `src/transaction.ts:62`): when the change
//! is made, not when it is painted.
//!
//! So the view reads its [`Clock`] as it starts one event, and every
//! handler of the event hands that time to the engine before it does
//! anything else. An adapter that forgot would leave every change at the
//! same instant, and a user typing across paragraphs for a minute would
//! get it all back from one Undo.
//!
//! The same clock times the frames: the extensions' [`Frame::dt`] is the
//! time between two frames' [`Clock::now`]. A host that runs its own
//! animations on a clock of its own (a test's, which only the test moves)
//! hands the view a [`Clock`] reading it, and the text's animations keep
//! time with the host's.
//!
//! [`SystemClock`] is a running application's. A test uses a
//! [`ManualClock`], which stands still until the test moves it, so
//! nothing depends on how fast the machine is.
//!
//! [`Frame::dt`]: crate::extension::Frame::dt
//!
//! ```
//! # use proseframe::view::clock::{Clock, ManualClock};
//! let clock = ManualClock::new(0);
//! let handle = clock.clone(); // the view holds one, the test the other
//! handle.advance(600);
//! assert_eq!(clock.now_ms(), 600);
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where an adapter reads the time of an event, in milliseconds, and the
/// instant a frame is drawn at.
pub trait Clock {
    /// Now, in milliseconds.
    fn now_ms(&self) -> u64;

    /// Now, as the instant a frame is drawn at: the extensions'
    /// [`Frame::dt`](crate::extension::Frame::dt) is the time between
    /// two frames' instants. The wall clock unless a clock says otherwise.
    fn now(&self) -> Instant {
        wall_now()
    }
}

fn wall_now() -> Instant {
    #[cfg(feature = "testing")]
    if let Some(now) = wall::now() {
        return now;
    }
    Instant::now()
}

/// A stand-in for the wall clock that [`SystemClock`] and the default
/// [`Clock::now`] read, for a host that draws frames headlessly at
/// instants it chooses (a frame-by-frame comparison of two builds): every
/// view's clock then keeps the host's time. Per thread, as GPUI's
/// foreground is.
#[cfg(feature = "testing")]
pub mod wall {
    use std::cell::Cell;
    use std::time::Instant;

    thread_local! {
        static NOW: Cell<Option<fn() -> Instant>> = const { Cell::new(None) };
    }

    /// Read the wall clock from `now` on this thread (`None`: the real one).
    pub fn set(now: Option<fn() -> Instant>) {
        NOW.set(now);
    }

    pub(super) fn now() -> Option<Instant> {
        NOW.get().map(|f| f())
    }

    /// Whether a stand-in is set.
    pub fn is_set() -> bool {
        NOW.get().is_some()
    }
}

impl std::fmt::Debug for dyn Clock + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn Clock").finish_non_exhaustive()
    }
}

/// Wall-clock time, in the format of `Date.now()` (milliseconds since the
/// Unix epoch), and monotonic: the epoch is read once, when the clock is
/// made, and the time since is an [`Instant`]'s. A system clock set back
/// while the application runs therefore cannot make a later change look
/// earlier than the one before it.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    epoch_ms: u64,
    start: Instant,
}

impl SystemClock {
    /// A clock reading the wall-clock time from now on.
    pub fn new() -> SystemClock {
        let epoch_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        #[cfg(feature = "testing")]
        let epoch_ms = if wall::is_set() {
            1_700_000_000_000
        } else {
            epoch_ms
        };
        SystemClock {
            epoch_ms,
            start: wall_now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> SystemClock {
        SystemClock::new()
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        self.epoch_ms + wall_now().saturating_duration_since(self.start).as_millis() as u64
    }
}

/// A clock that stands still until it is moved: a test's. Clones share
/// one time, so a test keeps a handle to the clock it gave the view.
///
/// Its frames stand still too: a frame drawn after the clock moved `ms`
/// is `ms` after the last ([`Clock::now`]), however long the machine took.
#[derive(Clone, Debug)]
pub struct ManualClock {
    ms: Arc<AtomicU64>,
    origin: Instant,
}

impl ManualClock {
    /// A clock at `ms`.
    pub fn new(ms: u64) -> ManualClock {
        ManualClock {
            ms: Arc::new(AtomicU64::new(ms)),
            origin: Instant::now(),
        }
    }

    /// Set the time.
    pub fn set(&self, ms: u64) {
        self.ms.store(ms, Ordering::Relaxed);
    }

    /// Move the time forward by `ms`.
    pub fn advance(&self, ms: u64) {
        self.ms.fetch_add(ms, Ordering::Relaxed);
    }
}

impl Default for ManualClock {
    fn default() -> ManualClock {
        ManualClock::new(0)
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.ms.load(Ordering::Relaxed)
    }

    fn now(&self) -> Instant {
        self.origin + Duration::from_millis(self.now_ms())
    }
}
