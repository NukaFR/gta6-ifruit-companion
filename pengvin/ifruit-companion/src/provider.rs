//! Opt-in native phone surface. The owner pushes finished pages and pulls
//! commands. No game callback, foreign buffer, or function pointer is retained.
use crate::{RGBA_BYTES, cues::Cue, mirror::Route, server::Bridge};
use std::{
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

static BRIDGE: Mutex<Weak<Bridge>> = Mutex::new(Weak::new());
const LEASE: Duration = Duration::from_millis(400);

pub(super) fn connect(bridge: &Arc<Bridge>) {
    *BRIDGE.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(bridge);
}

pub(super) fn disconnect(bridge: &Arc<Bridge>) {
    let mut receiver = BRIDGE.lock().unwrap_or_else(|e| e.into_inner());
    if receiver.ptr_eq(&Arc::downgrade(bridge)) {
        *receiver = Weak::new();
    }
}

struct Owner {
    id: usize,
    predecessor: Option<u64>,
    revision: u64,
    until: Instant,
    picture: Option<Arc<Vec<u8>>>,
    verified: u64,
    submitted: bool,
    repainting: bool,
}

#[derive(Default)]
struct Layer {
    revision: u64,
    pixels: Arc<Vec<u8>>,
    sent: u64,
}

#[derive(Default)]
pub(crate) struct Surface {
    owner: Option<Owner>,
    closed: Option<u64>,
    layer: Layer,
    conflict_until: Option<Instant>,
    generation: u64,
}

impl Surface {
    fn expire(&mut self, now: Instant) {
        if self.owner.as_ref().is_some_and(|o| now >= o.until) {
            self.owner = None;
        }
        if self.conflict_until.is_some_and(|at| now >= at) {
            self.conflict_until = None;
        }
    }

    fn show(&mut self, id: usize, revision: u64, data: &[u8], watching: bool, now: Instant) {
        self.expire(now);
        self.closed = None;
        let until = now + LEASE;
        let mut predecessor = None;
        if let Some(owner) = &mut self.owner {
            if owner.id != id {
                // No last-writer-wins. Require a full lease without a competitor.
                owner.picture = None;
                owner.submitted = false;
                owner.repainting = false;
                owner.predecessor = None;
                self.conflict_until = Some(until);
                return;
            }
            if owner.revision > revision {
                return;
            }
            if owner.revision != revision {
                predecessor = (owner.submitted || owner.repainting).then_some(self.generation);
                self.owner = None;
            }
        }
        if self.owner.is_none() {
            self.generation = self.generation.wrapping_add(1) | (1 << 63);
            self.owner = Some(Owner {
                id,
                predecessor,
                revision,
                until,
                picture: None,
                verified: 0,
                submitted: false,
                repainting: false,
            });
        }
        let o = self.owner.as_mut().unwrap();
        o.until = until;
        if watching && self.conflict_until.is_none() && o.picture.is_none() {
            o.picture = Some(Arc::new(data.to_vec()));
        }
    }

    // A new surface after close, conflict or expiry must never confirm
    // a recent tap intended for the former owner, even if its ID is reused.
    pub(super) fn predecessor(&self) -> Option<u64> {
        self.owner
            .as_ref()
            .filter(|o| o.submitted)
            .and_then(|o| o.predecessor)
            .or(self.closed)
    }

    pub(super) fn repainting(&self) -> bool {
        self.owner.as_ref().is_some_and(|o| o.repainting)
    }

    pub(super) fn layer_revision(&self) -> u64 {
        self.layer.revision
    }

    fn close(&mut self, id: usize, now: Instant) {
        self.expire(now);
        if let Some(owner) = &self.owner
            && owner.id == id
        {
            self.closed =
                (owner.submitted && self.conflict_until.is_none()).then_some(self.generation);
            self.owner = None;
        }
    }

    pub(super) fn sample_layer(&mut self, paint: Option<&crate::mirror::Paint>) {
        let layer = &mut self.layer;
        layer.revision = paint.map_or(0, |p| p.layer(layer.revision, &mut layer.pixels));
    }

    pub(super) fn route(
        &mut self,
        base: Route,
        watching: bool,
        busy: bool,
        now: Instant,
    ) -> (Route, Option<Arc<Vec<u8>>>) {
        self.expire(now);
        let layer = &mut self.layer;
        if !watching
            || self.owner.is_some()
            || self.conflict_until.is_some()
            || base != Route::Native
            || layer.revision == 0
            || layer.revision == u64::MAX
        {
            layer.sent = 0;
        }
        if !watching {
            if let Some(o) = &mut self.owner {
                o.submitted = false;
                o.repainting = false;
                o.picture = None;
                o.verified = 0;
            }
            return (base, None);
        }
        if self.conflict_until.is_some() {
            return (Route::Protected, None);
        }
        let blocked = layer.revision == u64::MAX || (layer.revision != 0 && base != Route::Native);
        let Some(o) = &mut self.owner else {
            if blocked {
                return (Route::Protected, None);
            }
            if layer.revision != 0 {
                // A VISE overlay can supply pixels without a public action
                // channel. Never redirect touches to the grid underneath.
                let send = layer.sent != layer.revision;
                layer.sent = layer.revision;
                return (Route::Layer, send.then(|| layer.pixels.clone()));
            }
            return (base.guard_overlay(busy), None);
        };
        // A private layer can own the native surface (including a VISE
        // native overlay), never an attached target or a host-managed app.
        if base != Route::Native || (o.verified != 0 && layer.revision == 0) {
            o.submitted = false;
            o.repainting = false;
            return (Route::Protected, None);
        }
        let Some(picture) = &o.picture else {
            return (Route::Protected, None);
        };
        // A provider may also use the host's layer API. Verify the
        // finished picture once per revision before enabling its input.
        // MAX can mean an unbound upload or an obscured picture. Never
        // treat it as a match or resume feedback without verifying pixels.
        if blocked
            || (layer.revision != 0 && o.verified != layer.revision && picture != &layer.pixels)
        {
            // The surface and layer are sampled independently. Keep a
            // record of the owner while neither picture can take input.
            o.repainting |= o.submitted || o.predecessor.is_some();
            o.submitted = false;
            return (Route::Protected, None);
        }
        o.repainting = false;
        o.verified = layer.revision;
        let pixels = (!o.submitted).then(|| picture.clone());
        o.submitted = true;
        (Route::Provider(self.generation), pixels)
    }

    fn input(
        &mut self,
        bridge: &Bridge,
        id: usize,
        revision: u64,
        command: u32,
        now: Instant,
    ) -> u64 {
        self.expire(now);
        let Some(o) = &self.owner else {
            return 0;
        };
        if o.id != id || !o.submitted || self.conflict_until.is_some() {
            return 0;
        }
        let ready = bridge.menu_ready();
        let mut menu = bridge.handset.lock().unwrap_or_else(|e| e.into_inner());
        let blocked = !ready || o.revision != revision;
        match command {
            2 | 3 => menu.poll_provider(self.generation, blocked || command == 3, now),
            5 => menu.poll_with_hits(self.generation, blocked, now),
            // For replies the revision slot carries the tap ticket.
            6..=9 => {
                let cue = hit_cue(command);
                let valid = menu.resolve_hit(self.generation, revision, cue.filter(|_| ready), now);
                u64::from(valid && ready)
            }
            _ => 0,
        }
    }
}

fn hit_cue(command: u32) -> Option<Cue> {
    match command {
        6 | 11 => Some(Cue::Select),
        7 | 12 => Some(Cue::Back),
        8 | 13 => Some(Cue::Move),
        _ => None,
    }
}

/// Optional, process-local ABI used by sdk/ifruit_phone.rs.
///
/// # Safety
/// For commands 1, 15 and 17 through 19, pixels must point to len immutable readable bytes for
/// the duration of this call. Other commands never use the pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ifruit_phone_v1(
    id: usize,
    revision: u64,
    pixels: *const u8,
    len: usize,
    command: u32,
) -> u64 {
    std::panic::catch_unwind(|| {
        if id == 0 {
            return 0;
        }
        let Some(bridge) = BRIDGE.lock().ok().and_then(|b| b.upgrade()) else {
            return 0;
        };
        if matches!(command, 15 | 17..=19)
            && revision != 0
            && len == crate::preview::LEN
            && !pixels.is_null()
        {
            // SAFETY: the provider lends exactly one packed 720 x 432 RGBA card.
            let data = unsafe { std::slice::from_raw_parts(pixels, len) };
            bridge.preview_list(
                id,
                revision,
                data,
                Instant::now(),
                command.saturating_sub(16) as u8,
            );
            return 0;
        }
        if command == 16 && revision == 0 && len == 0 {
            bridge.preview_card(id, 0, &[], Instant::now());
            return 0;
        }
        if command == 4 && pixels.is_null() && len == 0 {
            // Worker receipts never acquire a surface or deliver input.
            return u64::from(bridge.confirm_menu(|menu| {
                menu.confirm_dispatch(
                    (id as u64 >> 32) as i32,
                    id as u32,
                    (revision >> 32) as u32,
                    revision as u32,
                    Instant::now(),
                )
            }));
        }
        if (10..=14).contains(&command) && pixels.is_null() && len == 0 {
            // An SDK callback may classify a dispatched tap but cannot
            // acquire a surface, generate input, or play a sound itself.
            let Ok(app) = u32::try_from(id) else {
                return 0;
            };
            let ready = bridge.menu_ready();
            let Ok(mut menu) = bridge.handset.lock() else {
                return 0;
            };
            let now = Instant::now();
            if command == 10 {
                return if ready {
                    menu.claim_registered(app, revision, now)
                } else {
                    0
                };
            }
            let cue = hit_cue(command).filter(|_| ready);
            return u64::from(menu.resolve_registered(app, revision, cue, now) && ready);
        }
        let Ok(mut surface) = bridge.surface.lock() else {
            return 0;
        };
        let now = Instant::now();
        match command {
            0 if revision == 0 => surface.close(id, now),
            1 if revision != 0 && !pixels.is_null() && len == RGBA_BYTES => {
                let data = unsafe { std::slice::from_raw_parts(pixels, len) };
                surface.show(id, revision, data, bridge.has_viewer(), now);
            }
            2 | 3 | 5..=9 if revision != 0 && len == 0 => {
                let value = surface.input(&bridge, id, revision, command, now);
                // Distinguish a supported but idle poll from a legacy host.
                return if command == 5 {
                    value | (1 << 63)
                } else {
                    value
                };
            }
            _ => (),
        }
        0
    })
    .unwrap_or(0)
}

#[cfg(test)]
#[path = "../sdk/ifruit_phone.rs"]
mod sdk;

#[cfg(test)]
mod tests {
    use super::{sdk::*, *};
    use crate::server::Control;

    #[test]
    fn feedback_requires_an_uninterrupted_change_by_the_same_owner() {
        let mut s = Surface::default();
        let now = Instant::now();
        s.show(1, 1, &[1], true, now);
        let first = s.route(Route::Native, true, false, now).0;
        s.show(1, 2, &[2], true, now);
        assert_eq!(s.predecessor(), None);
        s.route(Route::Native, true, false, now);
        assert_eq!(Some(first), s.predecessor().map(Route::Provider));
        s.show(2, 1, &[3], true, now);
        assert_eq!(s.predecessor(), None);
        s.show(1, 3, &[4], true, now + LEASE);
        assert_eq!(s.predecessor(), None);
        let new = s.route(Route::Native, true, false, now + LEASE).0;
        s.close(2, now + LEASE);
        assert_eq!(s.predecessor(), None);
        s.close(1, now + LEASE);
        assert_eq!(Some(new), s.predecessor().map(Route::Provider));
        s.show(2, 2, &[5], true, now + LEASE);
        assert_eq!(s.predecessor(), None);
    }

    #[test]
    fn passive_texture_never_claims_inputs_and_replays_after_a_gap() {
        let mut s = Surface::default();
        let now = Instant::now();
        let read = |s: &mut Surface| s.route(Route::Native, true, true, now);
        assert_eq!(read(&mut s), (Route::Protected, None));
        s.layer.revision = u64::MAX;
        assert_eq!(read(&mut s), (Route::Protected, None));
        s.layer.revision = 1;
        s.layer.pixels = Arc::new(vec![7]);
        let (route, frame) = read(&mut s);
        assert_eq!(route, Route::Layer);
        assert_eq!(route.managed(), 0);
        assert_eq!(frame.unwrap().as_slice(), [7]);
        assert_eq!(read(&mut s), (Route::Layer, None));
        s.layer.revision = 2;
        s.layer.pixels = Arc::new(vec![8]);
        assert_eq!(read(&mut s).1.unwrap().as_slice(), [8]);
        assert_eq!(
            s.route(Route::Overlay, true, false, now),
            (Route::Protected, None)
        );
        assert!(read(&mut s).1.is_some());
        assert_eq!(
            s.route(Route::Native, false, true, now),
            (Route::Native, None)
        );
        assert!(read(&mut s).1.is_some());
        s.sample_layer(None);
        assert_eq!(read(&mut s), (Route::Protected, None));
        assert_eq!(
            s.route(Route::Native, true, false, now),
            (Route::Native, None)
        );
    }

    #[test]
    fn private_repaint_can_arrive_in_either_order_but_never_switch_owner() {
        for pixels_first in [false, true] {
            for conflict in [false, true] {
                let mut s = Surface::default();
                let now = Instant::now();
                let read = |s: &mut Surface| s.route(Route::Native, true, true, now).0;
                s.layer.revision = 1;
                s.layer.pixels = Arc::new(vec![1]);
                s.show(7, 1, &[1], true, now);
                let Route::Provider(first) = read(&mut s) else {
                    panic!()
                };
                let pixels = |s: &mut Surface| {
                    s.layer.revision = 2;
                    s.layer.pixels = Arc::new(vec![2]);
                };
                if pixels_first {
                    pixels(&mut s);
                } else {
                    s.show(7, 2, &[2], true, now);
                }
                assert_eq!(read(&mut s), Route::Protected);
                assert!(s.repainting());
                assert_eq!(s.predecessor(), None);
                assert!(!s.owner.as_ref().unwrap().submitted);
                if conflict {
                    s.show(8, 1, &[3], true, now);
                }
                if pixels_first {
                    s.show(7, 2, &[2], true, now);
                } else {
                    pixels(&mut s);
                }
                let next = read(&mut s);
                assert!(!s.repainting());
                if conflict {
                    assert_eq!(next, Route::Protected);
                    assert_eq!(s.predecessor(), None);
                } else {
                    assert_eq!(next, Route::Provider(first + 1));
                    assert_eq!(s.predecessor(), Some(first));
                }
            }
        }
    }

    #[test]
    fn unbound_upload_needs_a_verified_new_page_before_feedback() {
        let mut s = Surface::default();
        let now = Instant::now();
        let read = |s: &mut Surface| s.route(Route::Native, true, true, now).0;
        s.layer.revision = 1;
        s.layer.pixels = Arc::new(vec![1]);
        s.show(7, 1, &[1], true, now);
        let Route::Provider(first) = read(&mut s) else {
            panic!()
        };
        s.layer.revision = u64::MAX;
        assert_eq!(read(&mut s), Route::Protected);
        assert!(s.repainting());
        assert_eq!(s.predecessor(), None);
        s.show(7, 2, &[2], true, now);
        assert_eq!(read(&mut s), Route::Protected);
        assert_eq!(s.predecessor(), None);
        s.layer.revision = 2;
        s.layer.pixels = Arc::new(vec![3]);
        assert_eq!(read(&mut s), Route::Protected);
        assert_eq!(s.predecessor(), None);
        s.layer.revision = 3;
        s.layer.pixels = Arc::new(vec![2]);
        assert_eq!(read(&mut s), Route::Provider(first + 1));
        assert_eq!(s.predecessor(), Some(first));
    }

    #[test]
    fn active_provider_requires_matching_visible_pixels() {
        let mut s = Surface::default();
        let now = Instant::now();
        let read = |s: &mut Surface| s.route(Route::Native, true, true, now);
        s.layer.pixels = Arc::new(vec![7]);
        s.layer.revision = 1;
        s.show(5, 1, &[6], true, now);
        assert_eq!(read(&mut s), (Route::Protected, None));
        assert!(!s.owner.as_ref().unwrap().submitted);
        s.show(5, 2, &[7], true, now);
        let (owner, frame) = read(&mut s);
        assert!(matches!(owner, Route::Provider(_)));
        assert_eq!(frame.unwrap().as_slice(), [7]);
        assert_eq!(read(&mut s), (owner, None));
        s.layer.revision = 2;
        s.layer.pixels = Arc::new(vec![8]);
        assert_eq!(read(&mut s), (Route::Protected, None));
        assert!(!s.owner.as_ref().unwrap().submitted);
        s.layer.revision = 0;
        assert_eq!(read(&mut s), (Route::Protected, None));
        s.layer.revision = 2;
        s.show(5, 3, &[8], true, now);
        assert!(matches!(read(&mut s).0, Route::Provider(_)));
        s.layer.revision = u64::MAX;
        assert_eq!(read(&mut s), (Route::Protected, None));
    }

    #[test]
    fn one_copy_per_picture_and_fresh_generation_after_close_or_expiry() {
        let mut state = Surface::default();
        let now = Instant::now();
        state.show(1, 1, &[1], false, now);
        assert!(state.owner.as_ref().unwrap().picture.is_none());
        state.show(1, 1, &[2], true, now);
        let (id, pixels) = state.route(Route::Native, true, true, now);
        assert!(matches!(id, Route::Provider(_)));
        assert_eq!(pixels.unwrap().as_slice(), [2]);
        state.show(1, 1, &[3], true, now);
        assert_eq!(state.route(Route::Native, true, true, now), (id, None));
        state.show(1, 2, &[4], true, now);
        state.show(1, 1, &[3], true, now);
        let (next, pixels) = state.route(Route::Native, true, true, now);
        assert_ne!(next, id);
        assert_eq!(pixels.unwrap().as_slice(), [4]);
        assert_eq!(
            state.route(Route::Native, true, true, now + LEASE),
            (Route::Protected, None)
        );
        state.show(1, 2, &[5], true, now + LEASE);
        assert_ne!(state.route(Route::Native, true, true, now + LEASE).0, next);
    }

    #[test]
    fn ambiguous_or_competing_surfaces_never_steal_focus() {
        let mut state = Surface::default();
        let now = Instant::now();
        for base in [
            Route::Overlay,
            Route::Protected,
            Route::Managed {
                app: 1,
                screen: 1,
                ticket: 0,
                landscape: false,
            },
        ] {
            state.show(1, 3, &[1], true, now);
            assert_eq!(
                state.route(base, true, false, now),
                (Route::Protected, None)
            );
        }
        state.show(1, 3, &[1], true, now);
        state.show(2, 1, &[2], true, now);
        assert_eq!(
            state.route(Route::Native, true, true, now),
            (Route::Protected, None)
        );
        state.show(2, 1, &[3], true, now + LEASE);
        let (id, pixels) = state.route(Route::Native, true, false, now + LEASE);
        assert!(matches!(id, Route::Provider(_)));
        assert_eq!(pixels.unwrap().as_slice(), [3]);
    }

    #[test]
    fn hit_testing_works_with_legacy_receivers() {
        unsafe extern "C" fn old(_: usize, _: u64, _: *const u8, _: usize, command: u32) -> u64 {
            u64::from(command == 2)
        }
        let p = Provider::receiver_for_test(old);
        assert_eq!(
            p.poll_with_hits(1, false, |_, _| Some(TapTarget::Back)),
            Some(Action::Tap(0., 0.))
        );
        assert_eq!(p.poll_with_hits(1, false, |_, _| None), None);
        assert_eq!(p.poll_with_hits(1, true, |_, _| panic!()), None);
        let mut called = 0;
        p.registered_tap(4, 11, 22, || {
            called += 1;
            Some(TapTarget::Back)
        });
        assert_eq!(called, 1);
    }

    // Exercise the actual callback ABI while this test owns the global bridge.
    fn registered_receipts(b: &Bridge, p: &'static Provider) {
        use crate::{cues::Cue, mirror::DIRECT};
        use std::sync::atomic::Ordering;
        let lock = || b.handset.lock().unwrap();
        let app = 71;
        let start = |stamp, landscape| {
            let generation = DIRECT | stamp;
            b.switch_route(Route::Direct {
                app,
                screen: 9,
                stamp,
                landscape,
                ticket: 0,
            });
            let mut menu = lock();
            let now = Instant::now();
            menu.refresh_provider(Some((generation, landscape)), now);
            for down in [true, false] {
                menu.touch(Some((0.2, 0.6, down)), None);
            }
            assert_eq!(menu.poll_registered(generation, app, false, now) & 255, 1);
            generation
        };
        let cue = |id| lock().provider_cue(id, Instant::now());
        let mut sounds = b.sounds.subscribe();
        for (stamp, side, target, expected) in [
            (2, false, Some(TapTarget::Back), Some(Cue::Back)),
            (3, true, Some(TapTarget::Move), Some(Cue::Move)),
            (4, true, Some(TapTarget::Select), Some(Cue::Select)),
            (5, false, None, None),
        ] {
            let id = start(stamp, side);
            let (x, y) = if side { (614, 409) } else { (102, 614) };
            p.registered_tap(app + 1, x, y, || None);
            p.registered_tap(app, x + 1, y, || None);
            assert_eq!(cue(id), Some(Cue::Select)); // ordinary legacy feedback
            let mut calls = 0;
            p.registered_tap(app, x, y, || {
                calls += 1;
                assert_eq!(cue(id), None);
                assert_eq!(lock().poll_registered(id, app, false, Instant::now()), 0);
                target
            });
            assert_eq!(calls, 1);
            p.registered_tap(app, x, y, || Some(TapTarget::Move));
            assert_eq!(cue(id), expected);
            assert!(
                sounds.try_recv().is_err(),
                "a label alone never plays audio"
            );
        }
        let old = start(6, false);
        p.registered_tap(app, 102, 614, || {
            start(7, false);
            Some(TapTarget::Back)
        });
        assert_eq!(cue(old), None);
        assert_eq!(cue(DIRECT | 7), Some(Cue::Select));
        p.registered_tap(app, 102, 614, || {
            b.window_focused.store(false, Ordering::Release);
            Some(TapTarget::Back)
        });
        b.window_focused.store(true, Ordering::Release);
        assert_eq!(cue(DIRECT | 7), None);
        assert!(b.surface.lock().unwrap().owner.is_none());
    }

    #[test]
    fn sdk_round_trip_drops_stale_blocked_and_unfocused_commands() {
        use std::sync::atomic::Ordering;
        let config = serde_json::from_str(r#"{"token":"test","pin":"test"}"#).unwrap();
        let b = Arc::new(Bridge::new(config));
        let viewer = b.latest.subscribe();
        for flag in [&b.ready, &b.visible, &b.window_focused] {
            flag.store(true, Ordering::Release);
        }
        b.switch_route(Route::Provider(1));
        connect(&b);
        let p = Provider::receiver_for_test(ifruit_phone_v1);
        registered_receipts(&b, p);
        b.switch_route(Route::Provider(1));
        let pixels = vec![1; RGBA_BYTES];
        let show = |page| {
            p.show(page, &pixels);
            let (route, frame) =
                b.surface
                    .lock()
                    .unwrap()
                    .route(Route::Native, true, true, Instant::now());
            let Route::Provider(id) = route else { panic!() };
            assert_eq!(frame.unwrap().len(), RGBA_BYTES);
            b.handset
                .lock()
                .unwrap()
                .refresh_provider(Some((id, false)), Instant::now());
        };
        let enqueue = || {
            assert!(
                b.handset
                    .lock()
                    .unwrap()
                    .buttons(&[Control::Button(0x0d, Duration::from_millis(42))], false)
            );
        };
        show(1);
        enqueue();
        assert_eq!(p.poll(1, true), None);
        assert_eq!(p.poll(1, false), None);
        enqueue();
        assert_eq!(p.poll(2, false), None);
        assert_eq!(p.poll(1, false), None);
        enqueue();
        b.window_focused.store(false, Ordering::Release);
        assert_eq!(p.poll(1, false), None);
        b.window_focused.store(true, Ordering::Release);
        assert_eq!(p.poll(1, false), None);
        enqueue();
        show(2);
        assert_eq!(p.poll(2, false), None);
        for down in [true, false] {
            b.handset
                .lock()
                .unwrap()
                .touch(Some((0.2, 0.6, down)), None);
        }
        assert_eq!(p.poll(2, false), Some(Action::Tap(0.2, 0.6)));
        show(3);
        enqueue();
        assert_eq!(p.poll(3, false), Some(Action::Accept));
        show(4);
        for y in [0.8, 0.7, 0.6, 0.5] {
            b.handset.lock().unwrap().touch(Some((0.5, y, true)), None);
            assert_eq!(p.poll(4, false), None);
        }
        b.handset
            .lock()
            .unwrap()
            .touch(Some((0.5, 0.46, false)), None);
        assert_eq!(p.poll(4, false), Some(Action::Scroll(4)));
        show(5);
        b.handset
            .lock()
            .unwrap()
            .touch(Some((0.5, 0.3, true)), None);
        b.handset
            .lock()
            .unwrap()
            .touch(Some((0.5, 0.9, true)), None);
        assert_eq!(p.poll(5, true), None);
        b.handset
            .lock()
            .unwrap()
            .touch(Some((0.5, 0.9, false)), None);
        assert_eq!(p.poll(5, false), None);
        use crate::cues::Cue;
        let tap = || {
            for down in [true, false] {
                b.handset
                    .lock()
                    .unwrap()
                    .touch(Some((0.2, 0.6, down)), None);
            }
        };
        let cue = || {
            let id = b.surface.lock().unwrap().generation;
            b.handset.lock().unwrap().provider_cue(id, Instant::now())
        };
        for (page, target, expected) in [
            (6, Some(TapTarget::Back), Some(Cue::Back)),
            (7, Some(TapTarget::Move), Some(Cue::Move)),
            (8, Some(TapTarget::Select), Some(Cue::Select)),
            (9, None, None),
        ] {
            show(page);
            tap();
            let action = p.poll_with_hits(page, false, |x, y| {
                assert_eq!((x, y), (0.2, 0.6));
                assert_eq!(cue(), None);
                target
            });
            assert_eq!(action, target.map(|_| Action::Tap(0.2, 0.6)));
            assert_eq!(cue(), expected);
        }
        show(10);
        tap();
        assert_eq!(
            p.poll_with_hits(10, false, |_, _| {
                show(11);
                Some(TapTarget::Back)
            }),
            None
        );
        assert_eq!(cue(), None);
        tap();
        assert_eq!(p.poll_with_hits(11, true, |_, _| panic!()), None);
        enqueue();
        assert_eq!(
            p.poll_with_hits(11, false, |_, _| panic!()),
            Some(Action::Accept)
        );
        show(12);
        tap();
        let id = std::ptr::from_ref(p) as usize;
        // SAFETY: none of the tested commands reads a pixel buffer.
        let exchange = |owner, value, command| unsafe {
            ifruit_phone_v1(owner, value, std::ptr::null(), 0, command)
        };
        let ticket = (exchange(id, 12, 5) >> 40) & 0x7f_ffff;
        assert_ne!(ticket, 0);
        assert_eq!(exchange(id + 1, ticket, 7), 0);
        assert_eq!(exchange(id, ticket + 1, 7), 0);
        assert_eq!(exchange(id, ticket, 8), 1);
        assert_eq!(exchange(id, ticket, 7), 0);
        assert_eq!(cue(), Some(Cue::Move));
        show(13);
        tap();
        let next = (exchange(id, 13, 5) >> 40) & 0x7f_ffff;
        assert_ne!(next, ticket);
        assert_eq!(exchange(id, ticket, 7), 0);
        assert_eq!(p.poll(13, true), None);
        assert_eq!(exchange(id, next, 7), 0);
        assert_eq!(cue(), None);
        show(14);
        enqueue();
        drop(viewer);
        assert_eq!(p.poll(14, false), None);
        p.close();
        assert!(b.surface.lock().unwrap().owner.is_none());
        // A worker can confirm only the one live VISE action. It must
        // neither need a provider surface nor open one as a side effect.
        let _viewer = b.latest.subscribe();
        let mut sounds = b.sounds.subscribe();
        let screen = crate::phone_display::Display {
            id: 37,
            generation: 1,
            width: 690,
            height: 1206,
            readable: true,
        };
        let now = Instant::now();
        let challenge = {
            let mut menu = b.handset.lock().unwrap();
            let probe = menu.tick(Some(screen), now).unwrap();
            let challenge = probe["challenge"].as_u64().unwrap() as u32;
            menu.acknowledge(
                serde_json::from_value(serde_json::json!({
                    "app":"sunshine","target":37,"revision":8,"challenge":challenge,
                    "open":true,"action_receipts":true
                }))
                .unwrap(),
                now,
            );
            challenge
        };
        enqueue();
        let event = b.handset.lock().unwrap().tick(Some(screen), now).unwrap();
        assert_eq!(event["seq"], 1);
        assert!(!p.confirm_action(38, challenge, 8, 1));
        assert!(!p.confirm_action(37, challenge + 1, 8, 1));
        assert!(!p.confirm_action(37, challenge, 7, 1));
        assert!(!p.confirm_action(37, challenge, 8, 2));
        assert!(sounds.try_recv().is_err());
        assert!(p.confirm_action(37, challenge, 8, 1));
        assert!(
            sounds
                .try_recv()
                .unwrap()
                .message(Instant::now())
                .unwrap()
                .contains("select")
        );
        assert!(!p.confirm_action(37, challenge, 8, 1));
        assert!(sounds.try_recv().is_err());
        assert!(b.surface.lock().unwrap().owner.is_none());
        disconnect(&b);
        p.show(5, &pixels);
        assert!(b.surface.lock().unwrap().owner.is_none());
    }
}
