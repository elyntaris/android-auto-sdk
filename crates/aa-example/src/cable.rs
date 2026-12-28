//! When USB claims the phone in a run that also takes it over Wi-Fi.
//!
//! Responsibilities: whether the phone is taken over USB, giving USB up after
//! repeated failures and taking it again after a replug.
//!
//! Does not own: looking at USB (the caller says whether the phone is there),
//! or ending sessions (see the `session` module).
//!
//! Dependencies: none.
//!
//! Constraints: no I/O of its own; time is passed in.

use std::time::{Duration, Instant};

/// USB attempts in a row with no session started after which wireless gets the
/// phone. Project default.
///
/// Satisfies: F-07, F-13
const MAX_ATTEMPTS: u8 = 3;
/// Time since the first attempt with no session after which wireless gets it even
/// with attempts left: one can take over half a minute. Project default.
///
/// Satisfies: F-07, F-13
const GIVE_UP_AFTER: Duration = Duration::from_secs(60);
/// How long the phone has to be off USB to count as unplugged; a switch to
/// accessory mode takes less. Project default, not measured.
///
/// Satisfies: F-07, F-13
const REPLUG: Duration = Duration::from_secs(5);

/// The phone's USB cable.
///
/// Satisfies: F-07, F-13
pub(crate) struct Cable {
    /// Whether the phone is on USB now.
    plugged: Box<dyn Fn() -> bool>,
    /// Attempts since a session started or the phone was unplugged.
    attempts: u8,
    /// When the first of them started.
    first_attempt: Option<Instant>,
    /// Whether an unplug has not been taken yet.
    unplugged: bool,
    /// Since when the phone has been off USB.
    gone_since: Option<Instant>,
    /// Whether USB had the phone at the last look.
    claimed: bool,
}

impl Cable {
    /// Returns a cable that asks `plugged` whether the phone is on USB.
    ///
    /// Satisfies: F-07, F-13
    pub(crate) fn new(plugged: Box<dyn Fn() -> bool>) -> Self {
        Self {
            plugged,
            attempts: 0,
            first_attempt: None,
            unplugged: false,
            gone_since: None,
            claimed: false,
        }
    }

    /// Returns whether USB has the phone at `now`, and wireless is shut out.
    ///
    /// Satisfies: F-07, F-13
    pub(crate) fn claimed(&mut self, now: Instant) -> bool {
        let plugged = (self.plugged)();
        let absent_since = if plugged {
            self.gone_since.take()
        } else {
            Some(*self.gone_since.get_or_insert(now))
        };
        if self.claimed
            && absent_since.is_some_and(|since| now.saturating_duration_since(since) >= REPLUG)
        {
            self.started();
            self.claimed = false;
            self.unplugged = true;
        }
        self.claimed |= plugged;
        let slow = self
            .first_attempt
            .is_some_and(|first| now.saturating_duration_since(first) >= GIVE_UP_AFTER);
        self.claimed && self.attempts < MAX_ATTEMPTS && !slow
    }

    /// Returns whether the phone has been unplugged since the last call.
    ///
    /// Satisfies: F-07, F-13
    pub(crate) fn take_unplugged(&mut self) -> bool {
        std::mem::take(&mut self.unplugged)
    }

    /// The phone is about to be opened over USB, at `now`. An attempt while it
    /// is off USB, as in a short absence, does not count.
    ///
    /// Satisfies: F-07, F-13
    pub(crate) fn attempted(&mut self, now: Instant) {
        if (self.plugged)() {
            self.attempts = self.attempts.saturating_add(1);
            self.first_attempt.get_or_insert(now);
        }
    }

    /// A session over USB started.
    ///
    /// Satisfies: F-07, F-13
    pub(crate) fn started(&mut self) {
        self.attempts = 0;
        self.first_attempt = None;
    }
}

#[cfg(test)]
mod tests {
    //! Tests of when USB claims the phone, with a stand-in cable; no USB.

    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    /// Returns a cable and the switch that plugs the phone in.
    fn cable() -> (Cable, Rc<Cell<bool>>) {
        let plugged = Rc::new(Cell::new(false));
        let seen = Rc::clone(&plugged);
        (Cable::new(Box::new(move || seen.get())), plugged)
    }

    /// Test case: TC-348
    /// Verifies: F-07, F-13
    #[test]
    fn three_failed_attempts_give_usb_up_until_a_replug() {
        let (mut cable, plugged) = cable();
        let now = Instant::now();
        assert!(!cable.claimed(now));
        plugged.set(true);
        for _ in 0..3 {
            assert!(cable.claimed(now));
            cable.attempted(now);
        }
        assert!(!cable.claimed(now));
        plugged.set(false);
        assert!(!cable.claimed(now));
        assert!(!cable.claimed(now + REPLUG));
        plugged.set(true);
        assert!(cable.claimed(now + REPLUG));
    }

    /// The phone leaves USB for a moment when it switches to accessory mode.
    ///
    /// Test case: TC-349
    /// Verifies: F-07, F-13
    #[test]
    fn a_short_absence_keeps_the_claim() {
        let (mut cable, plugged) = cable();
        let now = Instant::now();
        plugged.set(true);
        assert!(cable.claimed(now));
        plugged.set(false);
        assert!(cable.claimed(now));
        assert!(cable.claimed(now + REPLUG.mul_f32(0.9)));
        assert!(!cable.claimed(now + REPLUG));
    }

    /// Test case: TC-350
    /// Verifies: F-07, F-13
    #[test]
    fn a_started_session_forgives_failures() {
        let (mut cable, plugged) = cable();
        let now = Instant::now();
        plugged.set(true);
        cable.attempted(now);
        cable.attempted(now);
        cable.started();
        cable.attempted(now);
        assert!(cable.claimed(now));
    }

    /// A phone that is off USB cannot fail there.
    ///
    /// Test case: TC-353
    /// Verifies: F-07, F-13
    #[test]
    fn an_attempt_without_the_phone_does_not_count() {
        let (mut cable, plugged) = cable();
        let now = Instant::now();
        plugged.set(true);
        assert!(cable.claimed(now));
        plugged.set(false);
        for _ in 0..3 {
            cable.attempted(now);
        }
        plugged.set(true);
        assert!(cable.claimed(now + REPLUG / 2));
    }

    /// Looks can be further apart than a replug takes.
    ///
    /// Test case: TC-354
    /// Verifies: F-07, F-13
    #[test]
    fn a_long_absence_seen_once_is_a_replug() {
        let (mut cable, plugged) = cable();
        let now = Instant::now();
        plugged.set(true);
        assert!(cable.claimed(now));
        assert!(!cable.take_unplugged());
        for _ in 0..3 {
            cable.attempted(now);
        }
        plugged.set(false);
        assert!(!cable.claimed(now));
        assert!(!cable.take_unplugged());
        plugged.set(true);
        assert!(cable.claimed(now + REPLUG));
        assert!(cable.take_unplugged());
        assert!(!cable.take_unplugged());
    }

    /// Three slow failures would keep wireless out for minutes.
    ///
    /// Test case: TC-355
    /// Verifies: F-07, F-13
    #[test]
    fn slow_failures_give_usb_up_in_time() {
        let (mut cable, plugged) = cable();
        let now = Instant::now();
        plugged.set(true);
        cable.attempted(now);
        assert!(cable.claimed(now + GIVE_UP_AFTER / 2));
        assert!(!cable.claimed(now + GIVE_UP_AFTER));
    }
}
