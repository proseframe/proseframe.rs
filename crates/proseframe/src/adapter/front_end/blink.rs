//! The caret's blink phase.
//!
//! ```
//! # use proseframe::adapter::front_end::blink::Blink;
//! # use std::time::Duration;
//! let mut blink = Blink::with_interval(Duration::from_millis(500));
//! blink.note_activity(1_000);                // after any edit or movement
//! assert!(blink.on(1_499));                  // solid for the first interval
//! assert!(!blink.on(1_500));                 // then off for one
//! let _wait = blink.next_toggle(1_200);      // when to ask for the next frame
//! ```

pub use crate::view::blink::Blink;
