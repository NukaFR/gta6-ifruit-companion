//! PengVIn phone availability and live UI detection on the script thread.
use super::Companion;
use pengvin_mod::{Host, phone::PhoneState};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct PhoneAccess {
    loading: bool,
    can_use: bool,
    task_running: bool,
}

impl PhoneAccess {
    fn ready(self) -> bool {
        !self.loading && self.can_use && !self.task_running
    }
}

/// The Reminders prompt can identify the grid when its label is published.
/// It may also be drawn with no matching label. Check the same
/// active label list as PengVIn's rico::keyboard_events::phone_app_grid.
/// Use checked host reads: prompts can be replaced while the UI updates.
fn reminders_prompt(host: Host) -> bool {
    const MANAGER: usize = 0x09e2_5800;
    if host.title_base() == 0 || (host.title_image_size() as usize) < MANAGER + 8 {
        return false;
    }
    let memory = host.memory();
    has_reminders(host.title_base().saturating_add(MANAGER), |at, out| {
        memory.read(at, out)
    })
}

fn has_reminders(manager_slot: usize, read: impl Fn(usize, &mut [u8]) -> bool) -> bool {
    const REMINDERS: u32 = 0x8bc2_dc0b;
    let pointer = |addr| {
        let mut bytes = [0; 8];
        let ok = read(addr, &mut bytes);
        let ptr = usize::from_le_bytes(bytes);
        (ok && (0x10000..=usize::MAX - 0xb64).contains(&ptr)).then_some(ptr)
    };
    let Some(manager) = pointer(manager_slot) else {
        return false;
    };
    let Some(list) = pointer(manager + 0x118) else {
        return false;
    };
    let mut count = [0; 2];
    if !read(manager + 0x120, &mut count) {
        return false;
    }
    (0..usize::from(u16::from_le_bytes(count)).min(64)).any(|i| {
        let mut label = [0; 4];
        pointer(list + i * 8).is_some_and(|prompt| {
            read(prompt + 0xb60, &mut label) && u32::from_le_bytes(label) == REMINDERS
        })
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct PhoneStatus {
    pub(super) visible: bool,
    pub(super) interactive: bool,
    pub(super) ready: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Home,
    Native,
}

impl Surface {
    fn read(phone: PhoneState, recovered: bool, native: impl FnOnce() -> bool) -> Option<Self> {
        if crate::grid::home(phone) {
            Some(Self::Home)
        } else if recovered && phone.flags == PhoneState::HOME && phone.open == 0 && native() {
            Some(Self::Native)
        } else {
            None
        }
    }
}

/// Some openings go directly from raising (active, 9) to -1 and
/// never publish a Reminders label. A normal opening or a closing task
/// must not be mistaken for this transition.
#[derive(Default)]
pub(super) struct Opening {
    raising: bool,
    recovered: bool,
    observed: Option<(Surface, Instant)>,
}

impl Opening {
    fn confirms_page(
        &mut self,
        active: bool,
        state: i32,
        access: Option<PhoneAccess>,
        was_visible: bool,
        now: Instant,
        page: impl FnOnce(bool) -> Option<Surface>,
    ) -> bool {
        if state != -1 || !was_visible || !access.is_some_and(|a| a.task_running && !a.loading) {
            *self = Self {
                raising: active && state == 9,
                ..Self::default()
            };
            return false;
        }
        // Even a live grid is too early for Escape while the hand rises.
        if !self.raising || active {
            self.observed = None;
            self.recovered = false;
            return false;
        }
        let Some(surface) = page(self.recovered) else {
            self.observed = None;
            return false;
        };
        // PengVIn can retain a screen flag for 150 ms. Require a renewed
        // free home first. Never carry its timer over to a covered page.
        let Some((previous, since)) = self.observed.filter(|(seen, _)| *seen == surface) else {
            self.observed = Some((surface, now));
            return false;
        };
        if now.saturating_duration_since(since) <= Duration::from_millis(150) {
            return false;
        }
        self.recovered |= previous == Surface::Home;
        self.recovered
    }
}

fn phone_status(
    active: bool,
    state: i32,
    access: Option<PhoneAccess>,
    was_visible: bool,
    grid: impl FnOnce() -> bool,
    free_home: impl FnOnce() -> bool,
) -> PhoneStatus {
    // During a fast reopen, state can go 9 -> -1 while the live grid is
    // still on the screen. The task alone also covers a real stow, when
    // Esc would pause the game. Require positive UI evidence to restore input.
    let continuing = access.is_some_and(|a| !a.loading && a.task_running);
    // An active ped with state -1 can also be putting the phone away.
    // Only recover that case on an established screen with both the
    // Reminders prompt and a free, selected launcher tile.
    let interactive = is_phone_interactive(active, state)
        || state < 0
            && continuing
            && (!active || was_visible)
            && grid()
            && (!active || free_home());
    // The grid prompt itself can disappear while the UI is updating.
    // Keep an established stream alive until the game releases the task.
    let visible = is_phone_visible(active, state) || interactive || was_visible && continuing;
    PhoneStatus {
        visible,
        interactive,
        ready: visible || access.is_some_and(PhoneAccess::ready),
    }
}

/// Phone is visually/functionally open (ignore `mode`, which stays 1 after stow).
#[inline]
fn is_phone_visible(active: bool, state: i32) -> bool {
    active || state >= 0
}

/// State 9 already draws the launcher while the hand is rising. Esc
/// still opens Pause until the active flag drops on that same screen.
#[inline]
fn is_phone_interactive(active: bool, state: i32) -> bool {
    state >= 0 && !(active && state == 9)
}

impl Companion {
    pub(super) fn phone_status(
        &self,
        ped: &[u64; 2],
        active: bool,
        state: i32,
        opening: &mut Opening,
    ) -> PhoneStatus {
        let access = if state < 0 {
            self.phone_access(ped)
        } else {
            None
        };
        let was_visible = self
            .bridge
            .visible
            .load(std::sync::atomic::Ordering::Relaxed);
        let home = || crate::grid::home(self.host.phone().state());
        let confirmed = opening.confirms_page(
            active,
            state,
            access,
            was_visible,
            Instant::now(),
            |recovered| {
                Surface::read(self.host.phone().state(), recovered, || {
                    self.capture.paint.native_page()
                })
            },
        );
        phone_status(
            active,
            state,
            access,
            was_visible,
            || confirmed || reminders_prompt(self.host),
            home,
        )
    }

    // Read the game signals on the script thread with the same two-cell
    // ped handle as the visible state. A missing sample must not authorize Up.
    fn phone_access(&self, ped: &[u64; 2]) -> Option<PhoneAccess> {
        let natives = self.host.natives();
        let flag = |id, args: &[u64]| unsafe {
            natives
                .call::<1>(id, args)
                .map(|result| result[0] as u8 != 0)
        };
        let task_running = flag(self.phone_task, &[ped[0], ped[1], 0])?;
        let loading = flag(self.loading_screen, &[])?;
        Some(PhoneAccess {
            loading,
            can_use: !loading
                && !task_running
                && flag(self.faded_in, &[])?
                && self
                    .wake
                    .as_ref()
                    .is_some_and(|w| w.allowed(self.host, ped)),
            task_running,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        input_queue::InputQueue,
        server::{self, Bridge},
    };
    use std::sync::atomic::Ordering;

    #[test]
    fn startup_waits_for_both_loading_and_phone_permission() {
        let mut access = PhoneAccess {
            loading: true,
            can_use: true,
            task_running: false,
        };
        // The first player sample can say yes even with the loading screen up.
        assert!(!access.ready());
        access.can_use = false;
        access.loading = false;
        assert!(!access.ready(), "the player still cannot use the phone");
        access.can_use = true;
        assert!(access.ready());
    }

    #[test]
    fn reopened_grid_survives_negative_state_but_real_stow_blocks_escape() {
        let task = PhoneAccess {
            loading: false,
            can_use: true,
            task_running: true,
        };
        let open = PhoneStatus {
            visible: true,
            interactive: true,
            ready: true,
        };
        // Recorded on a rapid reopen: 9 for one frame, then -1 even as
        // the UI, Reminders prompt and the ped's phone task remain live.
        for established in [false, true] {
            let opening = phone_status(true, 9, None, established, || true, || true);
            assert!(opening.visible && opening.ready && !opening.interactive);
        }
        assert_eq!(phone_status(false, 9, None, true, || false, || false), open);
        assert!(phone_status(true, -1, Some(task), false, || true, || false).visible);
        assert_eq!(
            phone_status(false, -1, Some(task), false, || true, || false),
            open
        );
        let stowing = phone_status(true, -1, Some(task), false, || false, || false);
        assert!(stowing.visible);
        assert!(!stowing.interactive);
        assert_eq!(
            phone_status(false, -1, Some(task), false, || false, || false),
            PhoneStatus::default()
        );
        // A stale prompt cannot keep a closed phone alive.
        let done = PhoneAccess {
            task_running: false,
            ..task
        };
        let closed = phone_status(false, -1, Some(done), false, || panic!("no task"), || false);
        assert!(closed.ready && !closed.visible && !closed.interactive);
        assert_eq!(
            phone_status(false, -1, None, false, || true, || false),
            PhoneStatus::default()
        );
    }

    #[test]
    fn missing_label_after_raising_requires_a_renewed_free_grid() {
        let start = Instant::now();
        let task = PhoneAccess {
            loading: false,
            can_use: false,
            task_running: true,
        };
        let free = PhoneState {
            flags: PhoneState::HOME | PhoneState::FREE,
            selected: 99,
            slot: 0,
            ..PhoneState::default()
        };
        let mut opening = Opening::default();
        let mut sample = |ms, active, state, phone| {
            let confirmed = opening.confirms_page(
                active,
                state,
                Some(task),
                true,
                start + Duration::from_millis(ms),
                |recovered| Surface::read(phone, recovered, || false),
            );
            phone_status(
                active,
                state,
                Some(task),
                true,
                || confirmed,
                || crate::grid::home(phone),
            )
        };
        // First wake on the RedMagic. No prompt label is readable, even
        // though the phone is showing its home. A held pose cannot grant Back.
        assert!(!sample(0, true, 9, free).interactive);
        assert!(!sample(900, true, -1, free).interactive);
        assert!(!sample(1300, true, -1, free).interactive);
        assert!(!sample(1400, false, -1, free).interactive);
        assert!(!sample(1550, false, -1, free).interactive);
        assert!(sample(1551, false, -1, free).interactive);
        assert!(sample(60000, false, -1, free).interactive);
        let mut at = 60000;
        for invalid in [
            PhoneState {
                selected: 0,
                ..free
            },
            PhoneState { slot: -1, ..free },
            PhoneState { open: 1, ..free },
            PhoneState {
                flags: PhoneState::HOME,
                ..free
            },
            PhoneState {
                flags: free.flags | PhoneState::LANDSCAPE,
                ..free
            },
        ] {
            assert!(!sample(at + 1, false, -1, invalid).interactive);
            assert!(!sample(at + 2, false, -1, free).interactive);
            assert!(sample(at + 200, false, -1, free).interactive);
            at += 200;
        }
        // Once the game reports an ordinary state this exception is over.
        sample(61000, false, 5, free);
        assert!(!sample(62000, false, -1, free).interactive);
        assert!(!sample(69000, false, -1, free).interactive);
    }

    #[test]
    fn native_page_needs_a_recovered_home_and_its_own_fresh_evidence() {
        let mut opening = Opening::default();
        let now = Instant::now();
        let task = Some(PhoneAccess {
            loading: false,
            can_use: false,
            task_running: true,
        });
        let home = PhoneState {
            flags: PhoneState::HOME | PhoneState::FREE,
            selected: 5,
            slot: 2,
            ..PhoneState::default()
        };
        let page = PhoneState {
            flags: PhoneState::HOME,
            ..home
        };
        let mut sample = |ms, state, phone, known| {
            opening.confirms_page(
                state == 9,
                state,
                task,
                true,
                now + Duration::from_millis(ms),
                |recovered| Surface::read(phone, recovered, || known),
            )
        };
        assert!(!sample(0, 9, home, false));
        assert!(!sample(100, -1, page, true));
        assert!(!sample(500, -1, page, true));
        assert!(!sample(600, -1, home, false));
        assert!(sample(760, -1, home, false));
        assert!(!sample(800, -1, page, true));
        assert!(!sample(950, -1, page, true));
        assert!(sample(951, -1, page, true));
        assert!(!sample(960, -1, page, false));
        assert!(!sample(970, -1, page, true));
        assert!(!sample(1200, -1, PhoneState { open: 7, ..page }, true));
        assert!(!sample(
            1400,
            -1,
            PhoneState {
                flags: page.flags | PhoneState::LANDSCAPE,
                ..page
            },
            true
        ));
        assert!(!sample(1600, -1, PhoneState::default(), true));
        assert!(!sample(1700, -1, home, false));
        assert!(sample(1900, -1, home, false));
        assert!(!sample(2000, 4, page, true));
        assert!(!sample(2300, -1, page, true));
        assert!(!sample(2600, -1, page, true));
    }

    #[test]
    fn continuing_task_or_cached_home_cannot_start_a_recovery() {
        let task = PhoneAccess {
            loading: false,
            can_use: false,
            task_running: true,
        };
        let now = Instant::now();
        for (active, state, access, visible) in [
            (false, 9, None, true),
            (false, 5, None, true),
            (true, 13, None, true),
            (false, -1, Some(task), false),
            (false, -1, None, true),
            (
                false,
                -1,
                Some(PhoneAccess {
                    loading: true,
                    ..task
                }),
                true,
            ),
            (
                false,
                -1,
                Some(PhoneAccess {
                    task_running: false,
                    ..task
                }),
                true,
            ),
        ] {
            let mut opening = Opening::default();
            let mut check = |a, s, access, v, t| {
                opening.confirms_page(a, s, access, v, now + Duration::from_millis(t), |_| {
                    Some(Surface::Home)
                })
            };
            assert!(!check(false, -1, Some(task), true, 0));
            assert!(!check(false, -1, Some(task), true, 300));
            assert!(!check(true, 9, None, false, 400));
            assert!(!check(false, -1, Some(task), true, 500));
            assert!(!check(active, state, access, visible, 600));
            assert!(!check(false, -1, Some(task), true, 800));
            assert!(!check(false, -1, Some(task), true, 1200));
        }
    }

    #[test]
    fn active_negative_state_requires_an_established_live_home() {
        let task = PhoneAccess {
            loading: false,
            can_use: false,
            task_running: true,
        };
        let check = |access, visible, prompt, free| {
            phone_status(true, -1, Some(access), visible, || prompt, || free).interactive
        };
        assert!(check(task, true, true, true));
        assert!(!check(task, false, true, true));
        assert!(!check(task, true, false, true));
        assert!(!check(task, true, true, false));
        assert!(!check(
            PhoneAccess {
                loading: true,
                ..task
            },
            true,
            true,
            true
        ));
        assert!(!check(
            PhoneAccess {
                task_running: false,
                ..task
            },
            true,
            true,
            true
        ));
    }

    #[test]
    fn a_missing_grid_prompt_preserves_video_but_never_grants_input() {
        let task = PhoneAccess {
            loading: false,
            can_use: true,
            task_running: true,
        };
        let mut status = phone_status(true, 9, None, false, || false, || false);
        for _ in 0..300 {
            status = phone_status(false, -1, Some(task), status.visible, || false, || false);
            assert!(status.visible && status.ready && !status.interactive);
        }
        assert!(phone_status(false, -1, Some(task), status.visible, || true, || false).interactive);
        for end in [
            Some(PhoneAccess {
                task_running: false,
                ..task
            }),
            Some(PhoneAccess {
                loading: true,
                ..task
            }),
            None,
        ] {
            let closed = phone_status(false, -1, end, true, || panic!("no live task"), || false);
            assert!(!closed.visible && !closed.interactive);
            assert!(
                !phone_status(false, -1, Some(task), closed.visible, || false, || false).visible
            );
        }
    }

    #[test]
    fn grid_confirmation_requires_a_readable_active_reminders_label() {
        let grid = |label: u32, count: u16, entry: usize| {
            has_reminders(0x10000, |addr, bytes| {
                match addr {
                    0x10000 => bytes.copy_from_slice(&0x20000usize.to_le_bytes()),
                    0x20118 => bytes.copy_from_slice(&0x30000usize.to_le_bytes()),
                    0x20120 => bytes.copy_from_slice(&count.to_le_bytes()),
                    0x30008 => bytes.copy_from_slice(&entry.to_le_bytes()),
                    0x40b60 => bytes.copy_from_slice(&label.to_le_bytes()),
                    _ => return false,
                }
                true
            })
        };
        assert!(grid(0x8bc2_dc0b, 2, 0x40000));
        assert!(!grid(0x8bc2_dc0b, 1, 0x40000));
        assert!(!grid(0, 2, 0x40000));
        assert!(!grid(0x8bc2_dc0b, u16::MAX, usize::MAX));
        assert!(!has_reminders(0x10000, |_, _| false));
    }

    #[test]
    fn fresh_pairing_waits_for_the_previous_phone_task_to_finish() {
        let bridge = Bridge::new(server::Config::test_config());
        let _viewer = bridge.latest.subscribe();
        let start = Instant::now();
        let mut input = InputQueue::new(start);
        let mut edges = Vec::new();
        let mut wake_sent = false;
        // Replay a new viewer during the gap between the screen disappearing
        // and the game releasing the ped's phone task, even across a long stall.
        for ms in [0, 1500, 30_000, 30_001, 30_100] {
            let access = PhoneAccess {
                loading: false,
                can_use: true,
                task_running: ms < 30_000,
            };
            let ready = phone_status(false, -1, Some(access), false, || false, || false).ready;
            bridge.ready.store(ready, Ordering::Relaxed);
            input.tick(
                start + Duration::from_millis(ms),
                |key, down| {
                    edges.push((ms, key, down));
                    true
                },
                &bridge,
                false,
                false,
                ready,
            );
            if !wake_sent && bridge.status_snapshot().ready {
                assert!(bridge.try_enqueue(&[server::Control::Open], false).is_ok());
                wake_sent = true;
            }
        }
        assert_eq!(edges, [(30_001, 0x26, true), (30_100, 0x26, false)]);
    }

    #[test]
    fn phone_visibility_ignores_stale_mode_and_guards_esc() {
        // Observed live tuples from GTA VI 1.0.2.1 on PengVIn:
        assert!(!is_phone_visible(false, -1));
        assert!(!is_phone_interactive(false, -1));
        // During stow animation: visually still active, but state is already -1 -> no Esc!
        assert!(is_phone_visible(true, -1));
        assert!(!is_phone_interactive(true, -1));
        // Open / app states (including state == 0):
        assert!(is_phone_visible(false, 0));
        assert!(is_phone_visible(true, 0));
        assert!(is_phone_visible(false, 5));
        assert!(is_phone_visible(false, 9));
        assert!(is_phone_visible(true, 9));
        assert!(is_phone_interactive(false, 0));
        assert!(is_phone_interactive(false, 5));
        assert!(!is_phone_interactive(true, 9));
        assert!(is_phone_interactive(false, 9));
    }
}
