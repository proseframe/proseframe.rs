//! The caret's blink phase.
//!
//! Not a timer — an adapter owns that — but the *phase*, which is the
//! part that is easy to get wrong: the caret is **solid for one whole
//! interval after every edit or movement**, and only then alternates.
//! A caret that starts blinking the instant a key is pressed flickers
//! while you type, which is what every first attempt does.
//!
//! The interval is style data
//! ([`crate::view::typography::CaretStyle::blink_interval`]), which a
//! front end's [`crate::adapter::front_end::Bound::prepare`] hands over every
//! frame ([`Blink::set_interval`]). Whether the caret is drawn at all (a
//! view that takes typing, focused, in a focused window) is
//! [`crate::adapter::front_end::FrontEnd::caret_visible`]; this says only
//! where in the cycle it is.
//!
//! It reads no clock of its own: it is told the time, in the milliseconds
//! of the front end's [`crate::view::clock::Clock`], which is the wall
//! clock in an application and a [`crate::view::clock::ManualClock`] in a
//! test, so a test's caret does not depend on how fast the machine is.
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
//!
//! An interval of zero is a caret that does not blink: always on, and no
//! frame to ask for.

pub use crate::view::blink::Blink;
