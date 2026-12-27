// Read-only observations of retail 1.0.2.1 UI providers. Layout references:
// elmariolo/vice-versa 3d2d55b (phone_state.cpp), VISE text_labels profile.
use super::*;
use crate::server::handset::{Call, Drive, directions};
use std::time::Instant;

static SCREEN_AT: AtomicU64 = AtomicU64::new(0);
static SCREEN: AtomicU64 = AtomicU64::new(0);
static PROVIDER: AtomicU64 = AtomicU64::new(0);
static TONE: AtomicU64 = AtomicU64::new(0);
static LABELS: AtomicBool = AtomicBool::new(false);
static HISTORY: Mutex<(u64, Vec<(u32, u32)>)> = Mutex::new((0, Vec::new()));

fn class(obj: u64) -> u32 {
    u32_at(u64_at(obj).wrapping_add(24))
}
#[cfg(windows)]
fn args(ctx: u64) -> u64 {
    u64_at(ctx)
}
#[cfg(windows)]
unsafe extern "C" fn register(_: usize, regs: *mut Regs) {
    // SAFETY: host provides the saved registers while this callback runs.
    let Some(r) = (unsafe { regs.as_ref() }) else {
        return;
    };
    let a = args(r.rcx);
    let obj = u64_at(a.wrapping_add(8));
    registered(u32_at(a), obj);
}
fn registered(name: u32, obj: u64) {
    if !ptr_ok(obj) {
        return;
    }
    match name {
        0xdd4396c6 => {
            SCREEN_AT.store(now_us(), Ordering::Release);
            SCREEN.store(obj, Ordering::Release);
        }
        0x82ea56e5 => PROVIDER.store(obj, Ordering::Release),
        _ => {}
    }
}
#[cfg(windows)]
unsafe extern "C" fn unregister(_: usize, regs: *mut Regs) {
    // SAFETY: host provides the saved registers while this callback runs.
    let Some(r) = (unsafe { regs.as_ref() }) else {
        return;
    };
    removed(u64_at(args(r.rcx)));
}
fn removed(obj: u64) {
    if obj != 0 {
        if SCREEN
            .compare_exchange(obj, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            TONE.store(0, Ordering::Release);
        }
        let _ = PROVIDER.compare_exchange(obj, 0, Ordering::AcqRel, Ordering::Relaxed);
    }
}
// VISE also owns the title entries. On PengVIn always use the host
// observer API, which can coexist with other mods and never skips a native.
#[cfg(unix)]
pub(crate) const UI_EVENTS: [u64; 2] = [0x74ec2c525d399f5c, 0xa6f162820ac173a1];

#[cfg(unix)]
pub(crate) unsafe extern "C" fn observe(
    _: usize,
    op: u64,
    args: *const u64,
    argc: u32,
    _: *mut u64,
) -> bool {
    if !args.is_null() && argc > 0 {
        // SAFETY: the host lends argc argument cells during this callback.
        let first = unsafe { args.read_unaligned() };
        if op == UI_EVENTS[0] {
            removed(first);
        } else if op == UI_EVENTS[1] && argc >= 2 {
            // SAFETY: checked argc above.
            registered(first as u32, unsafe { args.add(1).read_unaligned() });
        }
    }
    false
}
const RINGS: [u32; 10] = [
    0x5f82227d, 0x1aac98d3, 0x40cce513, 0xa8503420, 0x969790af, 0x55960ea5, 0x843aebee, 0xc53dedf7,
    0xb3064988, 0x21752790,
];
pub(crate) fn ring(cue: u32) {
    if let Some(n) = RINGS.iter().position(|&x| x == cue) {
        TONE.store((now_us() << 8) | (n + 1) as u64, Ordering::Release);
    }
}
#[cfg(windows)]
unsafe extern "C" fn sound(_: usize, regs: *mut Regs) {
    // SAFETY: host provides the saved registers while this callback runs.
    let Some(r) = (unsafe { regs.as_ref() }) else {
        return;
    };
    let a = args(r.rcx);
    if u32_at(a) == 4 {
        ring(u32_at(a.wrapping_add(8)));
    }
}
pub(super) fn install(host: Host, base: usize) {
    let matches = |rva: usize, expected: &[u8]| {
        let mut bytes = vec![0; expected.len()];
        host.memory().read(base + rva, &mut bytes) && bytes == expected
    };
    // Validate each label dependency before calling the game's text table.
    LABELS.store(
        matches(
            0x1cd5270,
            &[
                0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0x8d, 0x3d, 0x3a, 0xf2, 0xe6, 0x08,
            ],
        ) && matches(
            0x4b40,
            &[
                0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28,
            ],
        ) && matches(0x4d9dab0, &[0x48, 0x8b, 0x01, 0xff, 0x49, 0x10, 0x75])
            && matches(
                0x37580d0,
                &[
                    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48,
                    0x83, 0xec, 0x78,
                ],
            )
            && matches(0x3756770, &[0x48, 0x8b, 0x41, 0x08, 0xc5, 0xf8, 0x57, 0xc0]),
        Ordering::Release,
    );
    #[cfg(windows)]
    let watching = {
        // VISE owns the five-byte function prologue. Its original path
        // rejoins after push rsi / sub rsp,0x30 with rcx still intact.
        const ENTRY: [u8; 7] = [0x83, 0x79, 0x10, 0, 0x48, 0x89, 0xce];
        let stage = |at: usize, tail: &[u8], cb: pengvin_mod::hooks::HookCallback| {
            let at = at + 5;
            let full = [&ENTRY[..], tail].concat();
            // SAFETY: the next seven bytes are whole non-relative instructions. The
            // conditional jump is checked for identification but never displaced.
            matches(at, &full)
                && unsafe {
                    host.hooks()
                        .stage_entry(base + at, &ENTRY, Some(cb), None, 0, Some(&HOOK_GATE))
                }
        };
        let watching = stage(0x44ce460, &[0x78, 0x7f], unregister)
            && stage(0x44ccee0, &[15, 136, 137, 0, 0, 0], register);
        watching && stage(0x4bf1fc0, &[15, 136, 149, 0, 0, 0], sound)
    };
    #[cfg(unix)]
    let watching = "native-watch";
    log_msg(&format!(
        "iFruit Companion: handset observers={watching} labels={}",
        LABELS.load(Ordering::Acquire)
    ));
}
fn label(id: u32) -> Option<String> {
    if id == 0 || !LABELS.load(Ordering::Acquire) {
        return None;
    }
    let base = TITLE_BASE.load(Ordering::Acquire) as u64;
    let lock = base + 0xab444b8;
    let mut selector = 0xffffffff00000000u64;
    call_rva(0x4b40, &[lock]);
    let entry = call_rva(
        0x37580d0,
        &[(&mut selector as *mut u64) as u64, id.into(), 1, 0],
    );
    let mut bytes = [0u8; 512];
    let mut count = 0;
    if ptr_ok(entry) && u64_at(u64_at(entry).wrapping_add(8)) == base + 0x3756770 {
        let ptr = u64_at(entry + 8);
        if (0x10000..(1 << 47)).contains(&ptr) {
            while count < bytes.len() {
                let Some(part) = copy::<16>(ptr + count as u64) else {
                    break;
                };
                let n = part.iter().position(|&b| b == 0).unwrap_or(part.len());
                bytes[count..count + n].copy_from_slice(&part[..n]);
                count += n;
                if n < 16 {
                    break;
                }
            }
        }
    }
    call_rva(0x4d9dab0, &[lock]);
    let text = std::str::from_utf8(&bytes[..count]).ok()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
fn reference(raw: u64) -> u32 {
    if raw <= u32::MAX as u64 {
        return raw as u32;
    }
    let value = u64_at(u64_at(raw.wrapping_add(24)).wrapping_add(40));
    if value >> 56 == 4 { value as u32 } else { 0 }
}
fn items(list: u64) -> Option<Vec<u64>> {
    if !ptr_ok(list) {
        return None;
    }
    let data = u64_at(list + 8);
    let n = u32_at(list + 16);
    if n == 0 {
        return Some(Vec::new());
    }
    if !ptr_ok(data) {
        return None;
    }
    let length = u32_at(data + 8);
    let cap = u32_at(data + 12);
    if n > length || length > cap || cap > 4096 {
        return None;
    }
    (n.saturating_sub(32)..n)
        .map(|i| {
            let wrapper = u64_at(data + 40 + 8 * u64::from(i));
            if !ptr_ok(wrapper) || class(wrapper) != 0x3300f2b0 {
                return None;
            }
            let item = u64_at(wrapper + 8);
            ptr_ok(item).then_some(item)
        })
        .collect()
}
fn message() -> Option<(u32, String, String)> {
    let provider = PROVIDER.load(Ordering::Acquire);
    if provider == 0 || class(provider) != 0x16978fa7 {
        return None;
    }
    let list = items(u64_at(provider + 40))?;
    let mut history = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    let mut current = Vec::new();
    let mut result = None;
    for obj in list {
        if class(obj) != 0x4c7e4923 || u8_at(obj + 32) == 0 {
            continue;
        }
        let uid = u32_at(obj + 8);
        let Some(body) = items(u64_at(obj + 40)).and_then(|mut v| v.pop()) else {
            continue;
        };
        let hash = match class(body) {
            0xf1d96bc4 => u32_at(body + 16),
            0x903cfebb | 0xcc2e90b3 => match u32_at(body + 20) {
                0 => reference(u64_at(body + 24)),
                id => id,
            },
            _ => continue,
        };
        current.push((uid, hash));
        if history.0 != provider || history.1.contains(&(uid, hash)) {
            continue;
        }
        let name = match u32_at(obj + 20) {
            0 => reference(u64_at(obj + 24)),
            id => id,
        };
        if let Some(text) = label(hash) {
            result = Some((
                uid ^ hash,
                label(name).unwrap_or_else(|| "iFruit".into()),
                text,
            ));
        }
    }
    *history = (provider, current);
    result
}
fn live_tone(tone: u64, registered: u64, now: u64) -> Option<u8> {
    let played = tone >> 8;
    (tone != 0
        && registered.saturating_sub(played) <= 2_000_000
        && now.saturating_sub(played) <= 60_000_000)
        .then_some(tone as u8)
}
fn call() -> Option<Call> {
    let obj = SCREEN.load(Ordering::Acquire);
    if obj == 0 || class(obj) != 0x15d17818 || u8_at(obj + 88) != 0 {
        return None;
    }
    let tone = TONE.load(Ordering::Acquire);
    // Only a matching player ringtone marks an incoming call. Never ring on
    // an outgoing call, a ringtone preview by itself or a nearby NPC's phone.
    let tone = live_tone(tone, SCREEN_AT.load(Ordering::Acquire), now_us())?;
    let name = label(reference(u64_at(obj + 56))).unwrap_or_else(|| "iFruit".into());
    Some(Call {
        object: obj,
        icon: u64_at(obj + 72),
        name,
        tone,
    })
}
type Native<'a> = dyn Fn(u64, &[u64]) -> Option<[u64; 2]> + 'a;
fn drive(invoke: &Native<'_>) -> Drive {
    let [a, b] = invoke(0x6471f11ff69d8a77, &[])?;
    if (a == 0 && b == 0) || invoke(0xe2da35f466854298, &[a, b, 0, 0, 0])?[0] & 1 == 0 {
        return None;
    }
    let target = || {
        if invoke(0x3954a11bdfd4e440, &[])?[0] & 1 == 0 {
            return None;
        }
        let xy = |v: u64| (f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32));
        let goal = xy(invoke(0x3c0878c4d64cf2f8, &[])?[0]);
        let here = xy(invoke(0x6c660bb25792a0f9, &[a, b, 1])?[0]);
        let heading = f32::from_bits(invoke(0x91d0aaf83dcf226a, &[a, b])?[0] as u32);
        directions(here, goal, heading)
    };
    Some(target())
}
pub(crate) fn sample(bridge: &Bridge, playing: bool, invoke: &Native<'_>) {
    let now = Instant::now();
    if bridge.status_tx.receiver_count() == 0 || !bridge.events.due(now) {
        return;
    }
    if playing {
        bridge.events.update(now, call(), message(), drive(invoke));
    } else {
        bridge.events.update(now, None, None, None);
    }
    bridge.notify_status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driving_is_optional_and_only_enabled_in_a_vehicle() {
        assert_eq!(drive(&|_, _| None), None);
        let xy = |x: f32, y: f32| u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32);
        for (car, map, result) in [
            (0, 0, None),
            (1, 0, Some(None)),
            (1, 1, Some(Some((50., 90.)))),
        ] {
            let handler = |hash, args: &[u64]| {
                Some(match hash {
                    0x6471f11ff69d8a77 => [77, 8],
                    0xe2da35f466854298 => {
                        assert_eq!(args, [77, 8, 0, 0, 0]);
                        [car, 0]
                    }
                    0x3954a11bdfd4e440 => [map, 0],
                    0x3c0878c4d64cf2f8 => [xy(80., -1.), 0],
                    0x6c660bb25792a0f9 => [xy(30., -1.), 0],
                    0x91d0aaf83dcf226a => [0, 0],
                    _ => panic!("unexpected native"),
                })
            };
            assert_eq!(drive(&handler), result);
        }
    }

    #[test]
    fn preview_from_an_earlier_screen_is_not_a_call() {
        assert_eq!(live_tone((1_000_000 << 8) | 2, 4_000_000, 4_100_000), None);
        assert_eq!(
            live_tone((1_000_000 << 8) | 2, 2_000_000, 2_100_000),
            Some(2)
        );
        assert_eq!(live_tone((1_000_000 << 8) | 2, 2_000_000, 62_000_000), None);
        assert_eq!(live_tone(0, 2, 3), None);
    }
}
