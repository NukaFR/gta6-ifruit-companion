//! Click for a real change of selection in a native list. The existing
//! listeners only note when a direction was used. No input is consumed.
use pengvin_mod::input::{
    PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_DPAD_RIGHT, PAD_DPAD_UP, Pad, VK_DOWN, VK_GAMEPAD_DPAD_RIGHT,
    VK_GAMEPAD_DPAD_UP, VK_LEFT,
};
use std::sync::atomic::{AtomicU64, Ordering};

pub fn arrow(key: u8) -> bool {
    matches!(key, VK_LEFT..=VK_DOWN | VK_GAMEPAD_DPAD_UP..=VK_GAMEPAD_DPAD_RIGHT)
}

pub fn steering(pad: &Pad) -> bool {
    pad.buttons & (PAD_DPAD_DOWN | PAD_DPAD_UP | PAD_DPAD_LEFT | PAD_DPAD_RIGHT) != 0
        || pad.left_x.abs().max(pad.left_y.abs()) >= 0.55
}

// The title can paint its final repeat just after key-up. Let that
// change consume one last direction, only after a sustained press.
// Neither the release nor an unchanged selection produces a cue.
#[derive(Default)]
pub struct Direction {
    started: AtomicU64,
    recent: AtomicU64,
}

impl Direction {
    pub fn key(&self, down: bool, now: u64) {
        if down {
            let _ = self
                .started
                .compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed);
            self.note(now);
        } else {
            let start = self.started.swap(0, Ordering::Relaxed);
            if start != 0 && now.saturating_sub(start) >= 350 {
                self.note(now);
            }
        }
    }

    pub fn note(&self, now: u64) {
        self.recent.store(now, Ordering::Release);
    }

    pub fn take(&self) -> u64 {
        self.recent.swap(0, Ordering::AcqRel)
    }
}

/// Switching between lists can restore the previous highlight without
/// selecting another row. Prefer the list that currently has focus.
pub fn highlight(focus: &[(u64, u64)], selected: u64, active: impl Fn(u64, u64) -> bool) -> u64 {
    focus
        .iter()
        .rev()
        .find(|&&(controller, widget)| active(controller, widget))
        .map_or(selected, |&(_, widget)| widget)
}

#[derive(Clone, Copy)]
pub struct Selection {
    pub root: u64,
    pub layer: u64,
    pub item: u64,
}

#[derive(Default)]
pub struct Navigation {
    last: Option<(Selection, u64)>,
    direction: Option<u64>,
}

const WINDOW: u64 = 160;

impl Navigation {
    pub fn update(
        &mut self,
        active: bool,
        direction: u64,
        now: u64,
        selected: Option<Selection>,
        held: impl FnOnce() -> bool,
    ) -> bool {
        if !active {
            *self = Self::default();
            return false;
        }
        if direction != 0 {
            self.direction = Some(direction);
        }
        // During layout the title can briefly have no selection. Keep
        // the old sample for one short window, never through a page change.
        let Some(current) = selected else {
            return false;
        };
        let Some((previous, at)) = self.last.replace((current, now)) else {
            self.direction = None;
            return false;
        };
        if previous.root != current.root
            || previous.layer != current.layer
            || now.saturating_sub(at) > WINDOW
        {
            self.direction = None;
            return false;
        }
        if previous.item == current.item {
            return false;
        }
        // The game can move again before the desktop starts repeating
        // the key. Query only the four arrows and only on an actual change.
        self.direction
            .take()
            .is_some_and(|t| now.saturating_sub(t) <= WINDOW)
            || held()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_return_to_the_remembered_row_can_change_lists_without_a_new_pick() {
        let focus = [(1, 10), (2, 20)];
        // The second list selected its first row most recently. Both
        // rows stay on screen even on a return to the first list.
        let mut nav = Navigation::default();
        let mut sample = |now, active| {
            let item = highlight(&focus, 20, |c, _| c == active);
            nav.update(
                true,
                now,
                now,
                Some(Selection {
                    root: 1,
                    layer: 2,
                    item,
                }),
                || false,
            )
        };
        assert!(!sample(1, 2));
        assert!(sample(10, 1));
        assert!(!sample(20, 1));
        assert!(sample(30, 2));
        assert_eq!(highlight(&focus, 10, |_, _| false), 10);
    }

    #[test]
    fn a_long_hold_can_paint_a_last_row_after_key_up() {
        let keys = Direction::default();
        let mut nav = Navigation::default();
        let row = |item| {
            Some(Selection {
                root: 1,
                layer: 2,
                item,
            })
        };
        let mut step = |now, item| nav.update(true, keys.take(), now, row(item), || false);
        assert!(!step(1, 1));
        keys.key(true, 10);
        assert!(step(20, 2));
        keys.key(false, 80);
        assert!(!step(95, 3));
        keys.key(true, 100);
        assert!(step(116, 4));
        for tick in [220, 320, 420, 520] {
            assert!(!step(tick, 4));
        }
        keys.key(true, 600);
        assert!(step(610, 5));
        keys.key(false, 635);
        assert!(!step(640, 5));
        assert!(step(667, 6));
        assert!(!step(680, 7));
        keys.key(false, 690);
        assert!(!step(700, 8));
    }

    #[test]
    fn only_fresh_same_page_directional_changes_click() {
        let mut nav = Navigation::default();
        let first = Selection {
            root: 1,
            layer: 2,
            item: 3,
        };
        let second = Selection { item: 4, ..first };
        assert!(!nav.update(true, 1, 1, Some(first), || false));
        assert!(!nav.update(true, 0, 3, Some(second), || false));
        assert!(!nav.update(true, 8, 8, Some(second), || false));
        assert!(!nav.update(true, 0, 10, None, || false));
        assert!(nav.update(true, 0, 20, Some(first), || false));
        assert!(!nav.update(true, 0, 21, Some(second), || false));
        assert!(!nav.update(true, 30, 30, Some(second), || false));
        assert!(!nav.update(true, 0, 151, Some(second), || false));
        assert!(!nav.update(true, 0, 200, Some(first), || false));
        assert!(!nav.update(
            true,
            208,
            208,
            Some(Selection { layer: 7, ..second }),
            || false
        ));
        assert!(!nav.update(true, 210, 210, Some(first), || false));
        assert!(!nav.update(false, 220, 220, None, || false));
        assert!(!nav.update(true, 0, 230, Some(second), || false));
        assert!(!nav.update(true, 500, 500, Some(first), || false));
        assert!(nav.update(true, 510, 510, Some(second), || false));
    }

    #[test]
    fn title_repeat_between_key_events_requires_a_held_arrow() {
        let mut nav = Navigation::default();
        let first = Selection {
            root: 1,
            layer: 2,
            item: 3,
        };
        let second = Selection { item: 4, ..first };
        let unchanged = || panic!("do not poll arrows without a focus change");
        assert!(!nav.update(true, 0, 1, Some(first), unchanged));
        assert!(nav.update(true, 10, 12, Some(second), unchanged));
        for tick in [90, 180, 270, 360] {
            assert!(!nav.update(true, 0, tick, Some(second), unchanged));
        }
        assert!(nav.update(true, 0, 390, Some(first), || true));
        assert!(!nav.update(true, 0, 401, Some(second), || false));
        assert!(!nav.update(false, 0, 402, None, unchanged));
        assert!(!nav.update(true, 0, 410, Some(first), unchanged));
    }

    #[test]
    fn directions_ignore_other_keys_buttons_and_controller_drift() {
        for key in [0x25, 0x26, 0x27, 0x28, 0xcb, 0xce] {
            assert!(arrow(key));
        }
        for key in [0x0d, 0x1b, 0x20, b'A', 0xd0] {
            assert!(!arrow(key));
        }
        let mut pad = Pad {
            left_x: 0.22,
            right_y: 1.0,
            buttons: 1,
            ..Default::default()
        };
        assert!(!steering(&pad));
        pad.left_y = -0.8;
        assert!(steering(&pad));
        pad.left_y = 0.0;
        pad.buttons = PAD_DPAD_LEFT;
        assert!(steering(&pad));
    }
}
