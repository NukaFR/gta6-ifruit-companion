//! A gesture belongs to exactly one acknowledged menu page. Its events
//! never enter the title's key queue, including when the receiver vanishes.
use crate::{cues::Cue, phone_display::Display, server::Control};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const PROBE: Duration = Duration::from_millis(95);
const TIMEOUT: Duration = Duration::from_millis(450);
// On a slow frame the VISE reply and display check can run in either
// order. The pair may preserve the picture, never queued input.
const RECHECK: Duration = Duration::from_millis(200);
const LIMIT: usize = 12;
const ROW_STEP: f32 = 0.067;

// Public catalog filters only. Bounds are thousandths of the upright
// texture. Never use the shared VISE event bus for private editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CatalogBox {
    left: u16,
    top: u16,
    right: u16,
    bottom: u16,
}

#[derive(Deserialize, Debug, PartialEq, Eq)]
pub(crate) struct Page {
    app: String,
    target: i32,
    challenge: u32,
    revision: u32,
    open: bool,
    #[serde(default)]
    tap_select: bool,
    #[serde(default)]
    back_only: bool,
    #[serde(default)]
    key_capture: bool,
    #[serde(default)]
    catalog_search: Option<CatalogBox>,
    #[serde(default)]
    swipe_pages: bool,
    #[serde(default)]
    swipe_rows: bool,
    #[serde(default)]
    swipe_values: bool,
    #[serde(default)]
    settle_home_back: bool,
    #[serde(default)]
    action_receipts: bool,
    #[serde(default)]
    local_only: bool,
    #[serde(default)]
    probe_seq: u32,
}

// Physical controls have a separate sequence and cannot carry app
// notifications, ring tones or touch confirmations.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Navigation {
    Move,
    Select,
    Back,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LocalNavigation {
    app: String,
    target: i32,
    challenge: u32,
    revision: u32,
    local_seq: u32,
    navigation: Navigation,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ScrollReceipt {
    app: String,
    target: i32,
    challenge: u32,
    revision: u32,
    scroll_seq: u32,
}

// Only the app knows whether a tap hit its painted Back control.
// Other inputs always keep their original meaning.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ActionReceipt {
    app: String,
    target: i32,
    challenge: u32,
    revision: u32,
    action_seq: u32,
    #[serde(default)]
    tap_back: bool,
}

#[derive(Clone, Copy)]
struct Action {
    touch_socket: Option<u64>,
    kind: &'static str,
    x: f32,
    y: f32,
    held_ms: Option<u32>,
}

fn button(c: &Control) -> Option<Action> {
    let Control::Button(code, _) = *c else {
        return None;
    };
    let kind = match code {
        0x26 => "up",
        0x28 => "down",
        0x25 => "left",
        0x27 => "right",
        0x0d => "accept",
        0x1b => "back",
        b'Q' => "tab_left",
        b'E' => "tab_right",
        _ => return None,
    };
    Some(Action {
        touch_socket: None,
        kind,
        x: 0.0,
        y: 0.0,
        held_ms: None,
    })
}

#[derive(Clone, Copy)]
struct Finger {
    start: Instant,
    origin: [f32; 2],
    anchor: [f32; 2],
    axis: Option<usize>,
}

#[derive(Clone, Copy)]
enum Recheck {
    Reply(u32),       // Host saw the same display. Wait for this exact poll.
    Display(Instant), // VISE answered first. Keep its original timestamp.
}

#[derive(Default)]
pub(crate) struct Session {
    display: Option<Display>,
    challenge: u32,
    last_local_seq: u32,
    last_probe: Option<Instant>,
    probe_seq: u32,
    answered: Option<u32>,
    rechecking: Option<Recheck>,
    repaint_due: bool,
    // The first probe starts a deadline. Only a matching page response may
    // extend it, even if we keep retrying the probe while waiting for a reply.
    deadline: Option<Instant>,
    owner: Option<Page>,
    search: Option<(u64, String, Instant)>,
    // Generation and logical orientation. Private providers have no
    // orientation signal, so only registered apps can set the second field.
    provider: Option<(u64, bool)>,
    conflict: bool,
    seq: u32,
    finger: Option<Finger>,
    queue: VecDeque<(Action, Instant)>,
    sent: Option<Instant>,
    feedback: Option<Cue>,
    feedback_socket: Option<u64>,
    feedback_is_tap: bool,
    // Unlike the per-page action sequence, tickets survive page resets.
    hit_ticket: u64,
    awaiting_hit: bool,
    // Only the renderer-dispatched app and exact logical pixel can
    // classify a registered tap. No coordinates leave the process.
    registered_tap: Option<(u32, u64)>,
    scroll_pending: bool,
}
impl Session {
    #[cfg(test)]
    pub(crate) fn test_page(&mut self, screen: Display, revision: u32) {
        let now = Instant::now();
        self.tick(Some(screen), now);
        self.acknowledge(
            Page {
                app: "test".to_owned(),
                target: screen.id,
                challenge: self.challenge,
                revision,
                open: true,
                tap_select: false,
                back_only: false,
                key_capture: false,
                catalog_search: None,
                swipe_pages: false,
                swipe_rows: false,
                swipe_values: false,
                settle_home_back: false,
                action_receipts: false,
                local_only: false,
                probe_seq: 0,
            },
            now,
        );
    }

    pub(crate) fn cancel(&mut self) {
        self.feedback = None;
        self.scroll_pending = false;
        self.clear_pending();
    }
    fn discard_hit(&mut self) {
        self.registered_tap = None;
        if self.awaiting_hit {
            self.awaiting_hit = false;
            self.feedback = None;
        }
    }
    fn clear_pending(&mut self) {
        self.discard_hit();
        self.search = None;
        self.queue.clear();
        self.finger = None;
    }
    pub(crate) fn reset(&mut self) {
        self.cancel();
        self.owner = None;
        self.last_local_seq = 0;
        self.provider = None;
        self.conflict = false;
        self.display = None;
        self.last_probe = None;
        self.answered = None;
        self.rechecking = None;
        self.repaint_due = false;
        self.deadline = None;
        self.sent = None;
        self.seq = 0;
    }
    fn expired(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|until| now >= until)
    }
    pub(crate) fn active(&self) -> bool {
        self.live_owner() && !self.owner.as_ref().is_some_and(|p| p.local_only)
    }
    fn live_owner(&self) -> bool {
        !self.conflict
            && self.rechecking.is_none()
            && (self.owner.is_some() || self.provider.is_some())
            && !self.expired(Instant::now())
    }
    // Physical input is sound-only. It cannot acknowledge a touch, keep
    // a page alive or grant control while the app has suspended input.
    pub(super) fn local_navigation(&mut self, event: &LocalNavigation) -> Option<Cue> {
        if event.local_seq <= self.last_local_seq
            || !self.live_owner()
            || !self.owner.as_ref().is_some_and(|p| {
                p.action_receipts
                    && !p.back_only
                    && p.app == event.app
                    && p.target == event.target
                    && p.challenge == event.challenge
                    && p.revision == event.revision
            })
        {
            return None;
        }
        self.last_local_seq = event.local_seq;
        Some(match event.navigation {
            Navigation::Move => Cue::Move,
            Navigation::Select => Cue::Select,
            Navigation::Back => Cue::Back,
        })
    }
    pub(crate) fn requires_route(&self) -> bool {
        self.provider.is_some()
            || self.back_only()
            || self.catalog_box().is_some()
            || self
                .owner
                .as_ref()
                .is_some_and(|p| p.swipe_rows || p.swipe_values)
    }
    pub(crate) fn attached_page(&self) -> bool {
        self.owner.is_some()
    }
    pub(crate) fn confirms_touch(&self) -> bool {
        self.provider.is_some()
            || self
                .owner
                .as_ref()
                .is_some_and(|p| p.action_receipts && !p.back_only)
    }
    pub(crate) fn feedback_socket(&self) -> Option<u64> {
        self.feedback_socket
    }
    pub(crate) fn tap_select(&self) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|page| page.tap_select && !page.back_only)
    }
    pub(crate) fn swipe_pages(&self) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|page| page.swipe_pages && !page.back_only)
    }
    pub(crate) fn back_only(&self) -> bool {
        self.owner.as_ref().is_some_and(|page| page.back_only)
    }
    pub(crate) fn key_capture(&self) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|page| page.back_only && page.key_capture)
    }
    pub(crate) fn settle_home_back(&self) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|page| page.settle_home_back)
    }
    pub(crate) fn catalog_box(&self) -> Option<CatalogBox> {
        let p = self.owner.as_ref()?;
        let b = p.catalog_search?;
        (self.active()
            && p.action_receipts
            && !p.tap_select
            && !p.back_only
            && !p.key_capture
            && self.display.is_some_and(|d| d.width < d.height)
            && b.left < b.right
            && b.top < b.bottom
            && b.right <= 1000
            && b.bottom <= 1000)
            .then_some(b)
    }

    pub(crate) fn search(&mut self, socket: u64, query: String) -> bool {
        if self.catalog_box().is_none()
            || self.touching()
            || !self.queue.is_empty()
            || self.search.is_some()
        {
            return false;
        }
        self.search = Some((socket, query, Instant::now()));
        true
    }

    pub(crate) fn disconnect_search(&mut self, socket: u64) {
        if self.search.as_ref().is_some_and(|q| q.0 == socket) {
            self.search = None;
        }
    }

    pub(crate) fn touching(&self) -> bool {
        self.finger.is_some()
    }
    pub(crate) fn idle_provider(&self) -> bool {
        self.provider.is_some() && self.active() && !self.touching() && self.queue.is_empty()
    }
    // An emitted command alone is not evidence of a hit. Wait for the same
    // app to change its page or close it. Probes and idle redraws are silent.
    const CUE_WINDOW: Duration = Duration::from_millis(250);
    pub(crate) fn cue_deadline(&self) -> Option<Instant> {
        Some(self.sent? + Self::CUE_WINDOW)
    }
    fn recent_cue(&self, now: Instant) -> Option<Cue> {
        let (cue, age) = self.pending_cue(now)?;
        (age <= Self::CUE_WINDOW).then_some(cue)
    }
    fn pending_cue(&self, now: Instant) -> Option<(Cue, Duration)> {
        if self.conflict || self.expired(now) {
            return None;
        }
        Some((self.feedback?, now.saturating_duration_since(self.sent?)))
    }
    // A worker can take two slow frames to confirm a hit or scroll.
    // A page heartbeat keeps the owner live, never the receipt itself.
    fn receipt_cue(&self, now: Instant) -> Option<Cue> {
        if !self.owner.as_ref()?.action_receipts {
            return self.recent_cue(now);
        }
        let (cue, age) = self.pending_cue(now)?;
        (age < TIMEOUT).then_some(cue)
    }
    // A highlight can change long before the final sprite batch arrives.
    // Accept a receipt only for the exact scroll still awaiting a result.
    pub(super) fn confirm_scroll(&mut self, receipt: &ScrollReceipt, now: Instant) -> bool {
        if self.scroll_pending
            && self.seq == receipt.scroll_seq
            && self.receipt_cue(now) == Some(Cue::Move)
            && self.owner.as_ref().is_some_and(|p| {
                p.swipe_rows
                    && p.target == receipt.target
                    && p.app == receipt.app
                    && p.challenge == receipt.challenge
                    && p.revision == receipt.revision
            })
        {
            self.feedback = None;
            self.scroll_pending = false;
            return true;
        }
        false
    }
    pub(super) fn confirm_action(&mut self, receipt: &ActionReceipt, now: Instant) -> Option<Cue> {
        if self.owner.as_ref()?.app != receipt.app || (receipt.tap_back && !self.feedback_is_tap) {
            return None;
        }
        let cue = self.confirm_dispatch(
            receipt.target,
            receipt.challenge,
            receipt.revision,
            receipt.action_seq,
            now,
        )?;
        Some(if receipt.tap_back { Cue::Back } else { cue })
    }
    // A display and challenge have at most one owner. A competing app
    // causes a conflict until a fresh challenge, even on the same target.
    pub(crate) fn confirm_dispatch(
        &mut self,
        target: i32,
        challenge: u32,
        revision: u32,
        seq: u32,
        now: Instant,
    ) -> Option<Cue> {
        let p = self.owner.as_ref()?;
        if !p.action_receipts
            || self.scroll_pending
            || self.seq != seq
            || p.target != target
            || p.challenge != challenge
            || p.revision != revision
        {
            return None;
        }
        let cue = self.receipt_cue(now)?;
        self.feedback = None;
        Some(cue)
    }
    pub(crate) fn page_cue(&self, page: &Page, now: Instant) -> Option<Cue> {
        let old = self.owner.as_ref()?;
        if old.action_receipts
            || self.scroll_pending
            || page.app != old.app
            || page.target != old.target
            || page.challenge != old.challenge
            || page.revision < old.revision
            || (page.open && page.revision == old.revision)
        {
            return None;
        }
        self.recent_cue(now)
    }
    pub(crate) fn provider_cue(&self, generation: u64, now: Instant) -> Option<Cue> {
        if self.awaiting_hit || self.provider?.0 != generation {
            return None;
        }
        self.recent_cue(now)
    }
    pub(crate) fn reject_feedback(&mut self, generation: u64) {
        if self.provider.is_some_and(|(id, _)| id == generation) {
            self.discard_hit();
            self.feedback = None;
        }
    }
    pub(crate) fn acknowledge(&mut self, page: Page, now: Instant) -> bool {
        // Another app on the same challenge causes a conflict. A successful
        // handoff always gets a fresh challenge, even on a reused target.
        let identity = |s: &Self| {
            s.owner.as_ref().map(|p| {
                (
                    p.challenge,
                    p.revision,
                    p.tap_select,
                    p.back_only,
                    p.key_capture,
                    p.catalog_search,
                    p.swipe_pages,
                    p.swipe_rows,
                    p.swipe_values,
                    p.settle_home_back,
                    (p.action_receipts, p.local_only),
                    s.conflict,
                )
            })
        };
        let before = identity(self);
        self.apply_page(page, now);
        before != identity(self)
    }
    fn within_recheck(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|until| now < until + RECHECK)
    }
    fn outstanding_poll(&self) -> bool {
        self.owner.is_some()
            && !self.conflict
            && self.answered.is_some_and(|seq| seq != self.probe_seq)
    }
    fn begin_recheck(&mut self, waiting: Recheck) {
        if self.owner.as_ref().is_some_and(|page| page.action_receipts) {
            // A hit already sent to a worker may still be confirmed
            // after the page check. Never requeue or resend the action.
            self.clear_pending();
        } else {
            self.cancel();
        }
        // Re-prime the next poll even if the stall ended just after one.
        self.last_probe = None;
        self.rechecking = Some(waiting);
    }
    fn apply_page(&mut self, mut page: Page, now: Instant) {
        // The sequence identifies one poll, not the contents of the page.
        let seq = std::mem::take(&mut page.probe_seq);
        if self.expired(now) {
            if !self.within_recheck(now) || self.owner.as_ref() != Some(&page) {
                self.reset();
                return;
            }
            match self.rechecking {
                Some(Recheck::Reply(expected)) if seq == expected => {}
                None if seq == self.probe_seq && self.outstanding_poll() => {
                    // No input until the host verifies the attachment too.
                    self.begin_recheck(Recheck::Display(now));
                    return;
                }
                _ => {
                    self.reset();
                    return;
                }
            }
        }
        if page.challenge != self.challenge
            || self.display.is_none_or(|d| d.id != page.target)
            || page.app.is_empty()
            || page.app.len() > 96
            || page.revision == 0
            || self.conflict
        {
            return;
        }
        if let Some(old) = &self.owner {
            if old.app != page.app {
                if page.open {
                    self.cancel();
                    self.conflict = true;
                }
                return;
            }
            if old.revision > page.revision {
                return;
            }
        }
        if !page.open {
            // Discard this challenge too. A delayed open with the same
            // revision must not re-arm a closed page on a reused surface.
            self.reset();
            return;
        }
        if self.owner.as_ref() != Some(&page) {
            self.answered = None;
            self.cancel();
            self.repaint_due = true;
            self.owner = Some(page);
        }
        // An older echo cannot turn an answered poll back into an
        // outstanding one, including across the sequence counter wrap.
        if seq != 0 && self.answered != Some(self.probe_seq) {
            self.answered = Some(seq);
        }
        self.rechecking = None;
        self.deadline = Some(now + TIMEOUT);
    }
    fn push(&mut self, a: Action) {
        if self.queue.len() < LIMIT {
            self.queue.push_back((a, Instant::now()))
        }
    }
    pub(crate) fn buttons(&mut self, controls: &[Control], replace: bool) -> bool {
        if !self.active()
            || controls.is_empty()
            || (self.back_only()
                && (!matches!(controls, [Control::Button(0x1b, _)])
                    || (!replace && !self.queue.is_empty())))
            || controls.iter().any(|c| button(c).is_none())
            || controls.len() + if replace { 0 } else { self.queue.len() } > LIMIT
        {
            return false;
        }
        if replace {
            self.cancel()
        }
        for c in controls {
            self.push(button(c).unwrap())
        }
        true
    }
    #[cfg(test)]
    pub(crate) fn touch(&mut self, point: Option<(f32, f32, bool)>, wheel: Option<i32>) {
        self.contact(point, wheel, None);
    }
    #[cfg(test)]
    pub(crate) fn contact(
        &mut self,
        point: Option<(f32, f32, bool)>,
        wheel: Option<i32>,
        held_ms: Option<u32>,
    ) {
        self.contact_from(point, wheel, held_ms, None);
    }
    pub(crate) fn contact_from(
        &mut self,
        point: Option<(f32, f32, bool)>,
        wheel: Option<i32>,
        held_ms: Option<u32>,
        socket: Option<u64>,
    ) {
        if !self.active() || self.back_only() {
            return;
        }
        if point.is_some_and(|(x, y, _)| !x.is_finite() || !y.is_finite()) {
            self.finger = None;
            return;
        }
        if let Some(w) = wheel {
            for _ in 0..w.unsigned_abs().min(5) {
                self.push(Action {
                    touch_socket: None,
                    kind: if w > 0 { "up" } else { "down" },
                    x: 0.,
                    y: 0.,
                    held_ms: None,
                });
            }
        }
        let Some((x, y, down)) = point else { return };
        // Keep the origin on the queued action, never on the shared pointer.
        let touch_socket = socket.filter(|_| self.confirms_touch());
        let p = [x.clamp(0., 1.), y.clamp(0., 1.)];
        let landscape = matches!(self.provider, Some((_, true)))
            || self.display.is_some_and(|d| d.width > d.height);
        // The drag anchor follows the app's axes. Keep the contact origin
        // and every reported x/y in stream coordinates, including taps.
        let position = if landscape { [p[1], 1. - p[0]] } else { p };
        let Some(mut finger) = self.finger.take() else {
            if down {
                self.finger = Some(Finger {
                    start: Instant::now(),
                    origin: p,
                    anchor: position,
                    axis: None,
                })
            }
            return;
        };
        // Measure both axes in units of the stream's long edge before
        // undoing its clockwise packing. The host rotates taps itself.
        let dx = (p[0] - finger.origin[0]) * 0.5;
        let dy = p[1] - finger.origin[1];
        let (dx, dy) = if landscape { (dy, -dx) } else { (dx, dy) };
        if finger.axis.is_none() && dx.hypot(dy) >= 0.021 {
            finger.axis = Some(usize::from(dy.abs() >= dx.abs()));
        }
        if finger.axis == Some(0)
            && let Some(page) = self
                .owner
                .as_ref()
                .filter(|p| p.swipe_pages || p.swipe_values)
        {
            // A paged form uses the same threshold everywhere. The app
            // alone knows if a control was painted under the initial touch.
            let threshold = if page.swipe_pages { 0.15 } else { 0.10 };
            if down {
                self.finger = Some(finger);
            } else if (position[0] - finger.anchor[0]).abs() >= threshold && dx.abs() > dy.abs() {
                let (kind, [x, y]) = match (page.swipe_values, dx > 0.) {
                    (true, true) => ("adjust_right", finger.origin),
                    (true, false) => ("adjust_left", finger.origin),
                    (false, true) => ("tab_left", p),
                    (false, false) => ("tab_right", p),
                };
                self.push(Action {
                    touch_socket,
                    kind,
                    x,
                    y,
                    held_ms: None,
                });
            }
            return;
        }
        // A selection-sensitive list retires its route after moving. Send
        // the whole drag once, so no step has to cross that boundary.
        if finger.axis == Some(1) && self.owner.as_ref().is_some_and(|p| p.swipe_rows) {
            let delta = finger.anchor[1] - position[1];
            if down {
                self.finger = Some(finger);
            } else if delta.abs() >= ROW_STEP && dy.abs() > dx.abs() {
                self.push(Action {
                    touch_socket,
                    kind: "scroll",
                    x: 0.,
                    y: delta,
                    held_ms: None,
                });
            }
            return;
        }
        if self.provider.is_some()
            && let Some(axis) = finger.axis
        {
            // Private layers often repaint after every step. Dispatch the
            // entire swipe once on release, against the original revision.
            if down {
                self.finger = Some(finger);
            } else if axis == 1 && dy.abs() >= 0.04 {
                self.push(Action {
                    touch_socket,
                    kind: "scroll",
                    x: 0.,
                    y: -dy,
                    held_ms: None,
                });
            } else if axis == 0 && dx.abs() >= 0.05 {
                self.push(Action {
                    touch_socket,
                    kind: if dx > 0. { "right" } else { "left" },
                    x: 0.,
                    y: 0.,
                    held_ms: None,
                });
            }
            return;
        }
        if let Some(axis) = finger.axis {
            // Drag the list with the finger. Horizontal movement follows
            // the direction of the gesture (folder navigation and steppers).
            let step = if axis == 1 { ROW_STEP } else { 0.15 };
            for _ in 0..5 {
                let amount = position[axis] - finger.anchor[axis];
                if amount.abs() < step {
                    break;
                }
                let kind = match (axis, amount > 0.) {
                    (1, true) => "up",
                    (1, false) => "down",
                    (_, true) => "right",
                    (_, false) => "left",
                };
                self.push(Action {
                    touch_socket,
                    kind,
                    x: p[0],
                    y: p[1],
                    held_ms: None,
                });
                finger.anchor[axis] += step * amount.signum();
            }
        } else if !down {
            // A late lift must never promote an ordinary tap to a hold.
            // Require an explicit client duration and a matching contact here.
            if let Some(ms) = held_ms {
                let elapsed = finger.start.elapsed().as_millis();
                if !(800..=30_000).contains(&ms)
                    || elapsed < 680
                    || elapsed.abs_diff(ms.into()) > 350
                {
                    return;
                }
            }
            // Commit on release, but keep the target under the original
            // press even if a little jitter crossed into the next row.
            self.push(Action {
                touch_socket,
                kind: "tap",
                x: finger.origin[0],
                y: finger.origin[1],
                held_ms,
            });
        }
        if down {
            self.finger = Some(finger)
        }
    }

    /// No picture yet, an earlier page, or the current page. A static
    /// target may have stopped drawing before we registered the watcher.
    pub(crate) fn viewer_tick(
        &mut self,
        display: Option<Display>,
        now: Instant,
        picture_current: Option<bool>,
    ) -> Option<Value> {
        let display = display.filter(|d| d.readable && d.id >= 0);
        let Some(current) = picture_current else {
            // Request pixels only. Do not establish a challenge or accept
            // any input until the first image has actually been published.
            self.tick(None, now);
            let d = display?;
            if self
                .last_probe
                .is_some_and(|last| now.duration_since(last) < PROBE)
            {
                return None;
            }
            self.last_probe = Some(now);
            return Some(json!({"kind":"repaint", "target":d.id}));
        };
        if !current {
            // Never allow the action-first branch in tick to consume an old
            // picture's input. An acknowledgment can arrive immediately after
            // a probe. Ask once without waiting for the next probe interval.
            self.cancel();
            if self.repaint_due {
                self.last_probe = None;
            }
        }
        self.repaint_due = false;
        let mut command = self.tick(display, now)?;
        if !current && command["kind"] == "probe" {
            command["repaint"] = Value::Bool(true);
        }
        Some(command)
    }

    pub(crate) fn tick(&mut self, display: Option<Display>, now: Instant) -> Option<Value> {
        let display = display.filter(|d| d.readable && d.id >= 0);
        if self.expired(now)
            && self.within_recheck(now)
            && self.display == display
            && self.outstanding_poll()
            && !matches!(self.rechecking, Some(Recheck::Reply(_)))
        {
            if let Some(Recheck::Display(reply)) = self.rechecking {
                self.rechecking = None;
                self.answered = Some(self.probe_seq);
                self.deadline = Some(reply + TIMEOUT);
            } else {
                // The reply must arrive before the next tick, even if
                // another probe goes out in the meantime.
                self.begin_recheck(Recheck::Reply(self.probe_seq));
            }
        } else if self.provider.is_some() || self.display != display || self.expired(now) {
            self.reset();
            self.display = display;
            if display.is_some() {
                self.challenge = self.challenge.wrapping_add(1).max(1);
                self.deadline = Some(now + TIMEOUT);
            }
        }
        let d = display?;
        if self.conflict {
            return None;
        }
        if let Some(last) = self.last_probe {
            if now.duration_since(last) < PROBE {
                return self.next_action(d.id, now);
            }
            // At low frame rates every tick can be probe-due. Give one
            // pending action a turn between probes instead of starving input.
            if self.sent.is_none_or(|sent| sent < last)
                && let Some(action) = self.next_action(d.id, now)
            {
                return Some(action);
            }
        }
        self.last_probe = Some(now);
        Some(
            json!({"target":d.id,"challenge":self.challenge,"kind":"probe",
            "probe_seq":self.next_probe_seq()}),
        )
    }

    fn next_probe_seq(&mut self) -> u32 {
        self.probe_seq = self.probe_seq.wrapping_add(1).max(1);
        self.probe_seq
    }

    fn next_action(&mut self, target: i32, now: Instant) -> Option<Value> {
        self.owner.as_ref()?;
        if let Some((socket, query, at)) = self.search.take()
            && now.saturating_duration_since(at) < Duration::from_millis(200)
            && self.catalog_box().is_some()
            && !self.touching()
            && self.queue.is_empty()
        {
            // Delivered once. Only a receipt from the owning page confirms it.
            self.discard_hit();
            self.seq = self.seq.wrapping_add(1);
            self.sent = Some(now);
            self.scroll_pending = false;
            self.feedback_socket = Some(socket);
            self.feedback_is_tap = false;
            self.feedback = Some(Cue::Select);
            let probe = self.next_probe_seq();
            let owner = self.owner.as_ref()?;
            return Some(
                json!({"app":owner.app,"revision":owner.revision,"target":target,
                "challenge":self.challenge,"seq":self.seq,"probe_seq":probe,
                "kind":"catalog_search","query":query}),
            );
        }
        let a = self.pop(now)?;
        let owner = self.owner.as_ref()?;
        let mut event = json!({"app":owner.app,"revision":owner.revision,"target":target,"challenge":self.challenge,
                "seq":self.seq,"kind":a.kind,"x":a.x,"y":a.y});
        if owner.action_receipts {
            event["probe_seq"] = self.next_probe_seq().into();
        }
        if let Some(ms) = a.held_ms {
            event["held_ms"] = ms.into();
        }
        if a.kind == "scroll" {
            event["rows"] = ((a.y / ROW_STEP) as i32).clamp(-5, 5).into();
        }
        Some(event)
    }

    pub(crate) fn refresh_provider(&mut self, provider: Option<(u64, bool)>, now: Instant) {
        if self.provider != provider || provider.is_none() || self.expired(now) {
            self.reset();
        }
        self.provider = provider;
        self.deadline = provider.map(|_| now + TIMEOUT);
    }

    pub(crate) fn poll_registered(
        &mut self,
        generation: u64,
        app: u32,
        blocked: bool,
        now: Instant,
    ) -> u64 {
        let action = self.poll_provider(generation, blocked, now);
        if action & 255 == 1 {
            // Match PengVIn's touch_app conversion, including the far edge.
            let pixel =
                |shift: u32, size: u64| (((action >> shift) & 65535) * size / 65535).min(size - 1);
            let (x, y) = (pixel(8, 512), pixel(24, 1024));
            let (x, y) = if self.provider.is_some_and(|(_, side)| side) {
                (y, 511 - x)
            } else {
                (x, y)
            };
            self.registered_tap = Some((app, x << 32 | y));
        }
        action
    }

    fn begin_hit(&mut self) -> u64 {
        self.hit_ticket = self.hit_ticket % 0x7f_ffff + 1;
        self.awaiting_hit = true;
        self.hit_ticket
    }

    pub(crate) fn claim_registered(&mut self, app: u32, point: u64, now: Instant) -> u64 {
        if self.awaiting_hit
            || self.registered_tap != Some((app, point))
            || self.recent_cue(now) != Some(Cue::Select)
        {
            return 0;
        }
        self.begin_hit()
    }

    pub(crate) fn resolve_registered(
        &mut self,
        app: u32,
        ticket: u64,
        cue: Option<Cue>,
        now: Instant,
    ) -> bool {
        let Some((generation, _)) = self.provider else {
            return false;
        };
        self.registered_tap.is_some_and(|(id, _)| id == app)
            && self.resolve_hit(generation, ticket, cue, now)
    }

    // Command 5 reserves bits 40..62 for a one-shot ticket. Until the
    // provider identifies its target even a new page cannot confirm a tap.
    pub(crate) fn poll_with_hits(&mut self, generation: u64, blocked: bool, now: Instant) -> u64 {
        let action = self.poll_provider(generation, blocked, now);
        if action & 255 != 1 {
            return action;
        }
        action | (self.begin_hit() << 40)
    }

    pub(crate) fn resolve_hit(
        &mut self,
        generation: u64,
        ticket: u64,
        cue: Option<Cue>,
        now: Instant,
    ) -> bool {
        if !self.awaiting_hit
            || ticket != self.hit_ticket
            || self.provider.is_none_or(|(id, _)| id != generation)
        {
            return false;
        }
        self.registered_tap = None;
        self.awaiting_hit = false;
        let valid = self.recent_cue(now) == Some(Cue::Select);
        self.feedback = if valid { cue } else { None };
        valid
    }

    pub(crate) fn poll_provider(&mut self, generation: u64, blocked: bool, now: Instant) -> u64 {
        if self.provider.is_none_or(|(id, _)| id != generation) {
            return 0;
        }
        // A registered callback can run between frame polls. An idle
        // renderer poll does not supersede a tap on the script thread.
        if self.registered_tap.is_none() {
            self.discard_hit();
        }
        if self.expired(now) {
            self.cancel();
            return 0;
        }
        if blocked {
            // A provider can poll while preparing the next frame. Drop
            // pending input without forgetting the command already taken.
            self.clear_pending();
            return 0;
        }
        let Some(a) = self.pop(now) else {
            return 0;
        };
        // v1 has no hold action. Never downgrade one into a tap.
        if a.held_ms.is_some() {
            self.feedback = None;
            return 0;
        }
        let xy = |v: f32| (v * 65535.).round() as u64;
        match a.kind {
            "tap" => 1 | (xy(a.x) << 8) | (xy(a.y) << 24),
            "up" => 2,
            "down" => 3,
            "left" => 4,
            "right" => 5,
            "back" => 6,
            "accept" => 7,
            "tab_left" => 8,
            "tab_right" => 9,
            "scroll" => {
                let steps = (a.y.abs() / 0.085).round().clamp(1., 5.) as u64;
                (if a.y > 0. { 10 } else { 11 }) | (steps << 8)
            }
            _ => 0,
        }
    }

    fn pop(&mut self, now: Instant) -> Option<Action> {
        if self
            .sent
            .is_some_and(|sent| now.duration_since(sent) < Duration::from_millis(42))
        {
            return None;
        }
        while let Some((a, queued)) = self.queue.pop_front() {
            if now.duration_since(queued) > Duration::from_millis(350) {
                continue;
            }
            self.discard_hit();
            self.seq = self.seq.wrapping_add(1);
            self.sent = Some(now);
            self.scroll_pending = a.kind == "scroll" && self.owner.is_some();
            self.feedback_socket = a.touch_socket;
            self.feedback_is_tap = a.kind == "tap";
            self.feedback = match a.kind {
                "tap" | "accept" => Some(Cue::Select),
                "back" => Some(Cue::Back),
                "up" | "down" | "left" | "right" | "tab_left" | "tab_right" | "scroll"
                | "adjust_left" | "adjust_right" => Some(Cue::Move),
                _ => None,
            };
            return Some(a);
        }
        None
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
