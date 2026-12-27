//! Gyro-driven phone weapon mode (Option A) for retail GTA VI 1.0.2.1.
//!
//! Hooks the attachment transform funnel so the held iFruit handset smoothly tilts and swings in
//! both 1st-person and 3rd-person without wobbling the camera:
//! - `AttachProcess` (`+0x0006_4010`): sets a thread-local guard (`IN_ATTACH_PROCESS`) so the
//!   camera caller of `ComputeAttachmentMatrix` is never modified.
//! - `GetLocalAttachMat` (`+0x04fa_a640`): applies the current bounded gyro orientation and swing
//!   arc offset strictly when inside `AttachProcess` and `child == ACTIVE_PHONE_ENTITY`.
//! - `ResolveEntity` (`+0x007b_a630`): called only on script tick to map the handset script handle
//!   to its exact `CEntity*` pointer.

use std::cell::Cell;
use std::f32::consts::PI;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
};

use pengvin_mod::{
    Host, LogLevel,
    detours::{DetourDesc, HOOK_OK},
    hooks::Natives,
};

use crate::server::Bridge;

type Entity = [u64; 2];

const RETAIL_1021_TIMESTAMP: u32 = 0x6af7_83d4;

// Verified retail GTA VI 1.0.2.1 RVAs and prologues.
const ATTACH_PROCESS_RVA: usize = 0x0006_4010;
const ATTACH_PROCESS_PROLOGUE: [u8; 17] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xe0, 0x00, 0x00,
    0x00,
];

const GET_LOCAL_ATTACH_MAT_RVA: usize = 0x04fa_a640;
const GET_LOCAL_ATTACH_MAT_PROLOGUE: [u8; 19] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x70, 0x48, 0x89, 0xce, 0x8b, 0x8a, 0x9c,
    0x00, 0x00, 0x00,
];

const RESOLVE_ENTITY_RVA: usize = 0x007b_a630;
const RESOLVE_ENTITY_PROLOGUE: [u8; 13] = [
    0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x96, 0xcc, 0xc7, 0xff, 0x48, 0x85, 0xc0,
];

pub(crate) const SWING_COOLDOWN_MS: u64 = 350;
pub(crate) const SWING_DURATION_MS: u64 = 220;
const IDLE_HOLD_MS: u64 = 400;
const IDLE_DECAY_END_MS: u64 = 700;

const MAX_YAW: f32 = 1.2;
const MAX_PITCH: f32 = 1.0;
const MAX_ROLL: f32 = 1.2;
const MIN_STRENGTH: f32 = 0.25;
const MAX_STRENGTH: f32 = 1.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LocalOffset {
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

impl LocalOffset {
    fn is_zero(self) -> bool {
        self.dx.abs() < 1e-5
            && self.dy.abs() < 1e-5
            && self.dz.abs() < 1e-5
            && self.yaw.abs() < 1e-5
            && self.pitch.abs() < 1e-5
            && self.roll.abs() < 1e-5
    }
}

/// Lock-free motion state shared between WebSocket ingress, script tick, and the attachment detour.
pub(crate) struct WeaponState {
    yaw: AtomicU32,
    pitch: AtomicU32,
    roll: AtomicU32,
    swing_dir_x: AtomicU32,
    swing_dir_y: AtomicU32,
    swing_strength: AtomicU32,
    last_update_ms: AtomicU64,
    swing_start_ms: AtomicU64,
    last_swing_ms: AtomicU64,
    next_hit_id: AtomicU64,
    pending_hit_id: AtomicU64,
    consumed_hit_id: AtomicU64,
}

impl Default for WeaponState {
    fn default() -> Self {
        Self::new()
    }
}

impl WeaponState {
    pub const fn new() -> Self {
        Self {
            yaw: AtomicU32::new(0),
            pitch: AtomicU32::new(0),
            roll: AtomicU32::new(0),
            swing_dir_x: AtomicU32::new(0),
            swing_dir_y: AtomicU32::new(0),
            swing_strength: AtomicU32::new(0),
            last_update_ms: AtomicU64::new(0),
            swing_start_ms: AtomicU64::new(0),
            last_swing_ms: AtomicU64::new(0),
            next_hit_id: AtomicU64::new(1),
            pending_hit_id: AtomicU64::new(0),
            consumed_hit_id: AtomicU64::new(0),
        }
    }

    #[inline]
    fn load_f32(slot: &AtomicU32) -> f32 {
        let v = f32::from_bits(slot.load(Ordering::Acquire));
        if v.is_finite() { v } else { 0.0 }
    }

    #[inline]
    fn store_f32(slot: &AtomicU32, value: f32) {
        let clean = if value.is_finite() { value } else { 0.0 };
        slot.store(clean.to_bits(), Ordering::Release);
    }

    pub fn reset(&self) {
        Self::store_f32(&self.yaw, 0.0);
        Self::store_f32(&self.pitch, 0.0);
        Self::store_f32(&self.roll, 0.0);
        Self::store_f32(&self.swing_dir_x, 0.0);
        Self::store_f32(&self.swing_dir_y, 0.0);
        Self::store_f32(&self.swing_strength, 0.0);
        self.last_update_ms.store(0, Ordering::Release);
        self.swing_start_ms.store(0, Ordering::Release);
        let id = self.pending_hit_id.load(Ordering::Acquire);
        self.consumed_hit_id.store(id, Ordering::Release);
    }

    /// Updates bounded handset pose and optionally starts an automatic swing arc.
    /// Returns `true` if a new swing was accepted.
    #[allow(clippy::too_many_arguments)]
    pub fn update_motion(
        &self,
        now_ms: u64,
        yaw: f32,
        pitch: f32,
        roll: f32,
        swing: bool,
        dir_x: f32,
        dir_y: f32,
        strength: f32,
    ) -> bool {
        if !yaw.is_finite() || !pitch.is_finite() || !roll.is_finite() {
            return false;
        }
        Self::store_f32(&self.yaw, yaw.clamp(-MAX_YAW, MAX_YAW));
        Self::store_f32(&self.pitch, pitch.clamp(-MAX_PITCH, MAX_PITCH));
        Self::store_f32(&self.roll, roll.clamp(-MAX_ROLL, MAX_ROLL));
        self.last_update_ms.store(now_ms, Ordering::Release);

        if !swing {
            return false;
        }
        if !dir_x.is_finite() || !dir_y.is_finite() || !strength.is_finite() {
            return false;
        }
        let last_swing = self.last_swing_ms.load(Ordering::Acquire);
        if last_swing != 0 && now_ms.saturating_sub(last_swing) < SWING_COOLDOWN_MS {
            return false;
        }
        if self
            .last_swing_ms
            .compare_exchange(last_swing, now_ms, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        let mut sx = dir_x.clamp(-1.0, 1.0);
        let mut sy = dir_y.clamp(-1.0, 1.0);
        let mag = (sx * sx + sy * sy).sqrt();
        if mag > 1.0 {
            sx /= mag;
            sy /= mag;
        } else if mag < 0.05 {
            sx = 0.0;
            sy = 0.0;
        }
        let power = strength.clamp(MIN_STRENGTH, MAX_STRENGTH);
        Self::store_f32(&self.swing_dir_x, sx);
        Self::store_f32(&self.swing_dir_y, sy);
        Self::store_f32(&self.swing_strength, power);
        self.swing_start_ms.store(now_ms, Ordering::Release);
        let hit_id = self.next_hit_id.fetch_add(1, Ordering::AcqRel);
        self.pending_hit_id.store(hit_id, Ordering::Release);
        true
    }

    pub fn current_transform(&self, now_ms: u64) -> LocalOffset {
        let last = self.last_update_ms.load(Ordering::Acquire);
        if last == 0 {
            return LocalOffset::default();
        }
        let idle_ms = now_ms.saturating_sub(last);
        let decay = if idle_ms <= IDLE_HOLD_MS {
            1.0
        } else if idle_ms >= IDLE_DECAY_END_MS {
            0.0
        } else {
            1.0 - (idle_ms - IDLE_HOLD_MS) as f32 / (IDLE_DECAY_END_MS - IDLE_HOLD_MS) as f32
        };

        let yaw_in = Self::load_f32(&self.yaw) * decay;
        let pitch_in = Self::load_f32(&self.pitch) * decay;
        let roll_in = Self::load_f32(&self.roll) * decay;

        let mut out = LocalOffset {
            dx: yaw_in * 0.06,
            dy: 0.0,
            dz: pitch_in * 0.04,
            yaw: yaw_in * 0.55,
            pitch: pitch_in * 0.42,
            roll: roll_in * 0.48,
        };

        let swing_start = self.swing_start_ms.load(Ordering::Acquire);
        if swing_start != 0 {
            let elapsed = now_ms.saturating_sub(swing_start);
            if elapsed < SWING_DURATION_MS {
                let t = elapsed as f32 / SWING_DURATION_MS as f32;
                let arc = (PI * t).sin().max(0.0).powf(0.7);
                let dir_x = Self::load_f32(&self.swing_dir_x);
                let dir_y = Self::load_f32(&self.swing_dir_y);
                let strength = Self::load_f32(&self.swing_strength).clamp(0.0, MAX_STRENGTH);
                out.dy += 0.22 * strength * arc;
                out.dx += dir_x * 0.26 * strength * arc;
                out.dz += dir_y * 0.14 * strength * arc;
                out.yaw += -dir_x * 1.05 * strength * arc;
                out.pitch += dir_y * 0.75 * strength * arc;
            }
        }
        out
    }

    pub fn take_pending_hit(&self) -> Option<(f32, f32, f32)> {
        let pending = self.pending_hit_id.load(Ordering::Acquire);
        let consumed = self.consumed_hit_id.load(Ordering::Acquire);
        if pending == 0 || pending == consumed {
            return None;
        }
        if self
            .consumed_hit_id
            .compare_exchange(consumed, pending, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let dir_x = Self::load_f32(&self.swing_dir_x);
            let dir_y = Self::load_f32(&self.swing_dir_y);
            let strength = Self::load_f32(&self.swing_strength).clamp(MIN_STRENGTH, MAX_STRENGTH);
            Some((dir_x, dir_y, strength))
        } else {
            None
        }
    }
}

/// Applies a local rotation and translation offset to a plain-float `Mat34V`
/// (rows `[0..3]`, `[4..7]`, `[8..11]`, translation `[12..15]`), strictly preserving
/// the four `w` lanes (`mat[3]`, `mat[7]`, `mat[11]`, `mat[15]`).
pub(crate) fn apply_local_mat(mat: &mut [f32; 16], offset: LocalOffset) {
    if offset.is_zero() {
        return;
    }
    let w0 = mat[3];
    let w1 = mat[7];
    let w2 = mat[11];
    let w3 = mat[15];

    let (sz, cz) = offset.yaw.sin_cos();
    let (sx, cx) = offset.pitch.sin_cos();
    let (sy, cy) = offset.roll.sin_cos();

    // R = Rz(yaw) * Rx(pitch) * Ry(roll)
    let r = [
        [cz * cy - sz * sx * sy, -sz * cx, cz * sy + sz * sx * cy],
        [sz * cy + cz * sx * sy, cz * cx, sz * sy - cz * sx * cy],
        [-cx * sy, sx, cx * cy],
    ];

    // Right-multiply the 3x3 basis rows: new_mat = mat * R.
    for row in 0..3 {
        let base = row * 4;
        let x = mat[base];
        let y = mat[base + 1];
        let z = mat[base + 2];
        mat[base] = x * r[0][0] + y * r[1][0] + z * r[2][0];
        mat[base + 1] = x * r[0][1] + y * r[1][1] + z * r[2][1];
        mat[base + 2] = x * r[0][2] + y * r[1][2] + z * r[2][2];
    }

    mat[12] += offset.dx;
    mat[13] += offset.dy;
    mat[14] += offset.dz;

    // Strictly preserve w lanes.
    mat[3] = w0;
    mat[7] = w1;
    mat[11] = w2;
    mat[15] = w3;
}

/// Packs `(x, y, z)` into the 16-byte / 2-cell `v3` layout expected by retail 1.0.2.1 natives.
#[inline]
pub(crate) fn pack_v3(x: f32, y: f32, z: f32) -> [u64; 2] {
    let xy = u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32);
    let zw = u64::from(z.to_bits());
    [xy, zw]
}

/// Unpacks a 16-byte / 2-cell `v3` return value from retail 1.0.2.1 natives.
#[inline]
pub(crate) fn unpack_v3(cells: [u64; 2]) -> [f32; 3] {
    [
        f32::from_bits(cells[0] as u32),
        f32::from_bits((cells[0] >> 32) as u32),
        f32::from_bits(cells[1] as u32),
    ]
}

// ---------------------------------------------------------------------------
// Detour globals and Win64 callbacks
// ---------------------------------------------------------------------------

type AttachProcessFn = unsafe extern "win64" fn(ext: *mut u8, flags: u32);
type GetLocalAttachMatFn =
    unsafe extern "win64" fn(out_local: *mut [f32; 16], child: *const u8, use_bone: bool) -> bool;
type ResolveEntityFn = unsafe extern "win64" fn(handle: *const Entity) -> *const u8;

static ORIG_ATTACH_PROCESS: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_LOCAL_ATTACH_MAT: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_PHONE_ENTITY: AtomicUsize = AtomicUsize::new(0);
static DETOUR_STATE: OnceLock<std::sync::Arc<WeaponState>> = OnceLock::new();

thread_local! {
    static IN_ATTACH_PROCESS: Cell<u32> = const { Cell::new(0) };
}

struct AttachGuard;
impl AttachGuard {
    fn enter() -> Self {
        IN_ATTACH_PROCESS.with(|c| c.set(c.get().saturating_add(1)));
        Self
    }
}
impl Drop for AttachGuard {
    fn drop(&mut self) {
        IN_ATTACH_PROCESS.with(|c| c.set(c.get().saturating_sub(1)));
    }
}

unsafe extern "win64" fn detour_attach_process(ext: *mut u8, flags: u32) {
    let orig_addr = ORIG_ATTACH_PROCESS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let _guard = AttachGuard::enter();
    let original: AttachProcessFn = unsafe { std::mem::transmute(orig_addr) };
    unsafe { original(ext, flags) };
}

unsafe extern "win64" fn detour_get_local_attach_mat(
    out_local: *mut [f32; 16],
    child: *const u8,
    use_bone: bool,
) -> bool {
    let orig_addr = ORIG_GET_LOCAL_ATTACH_MAT.load(Ordering::Acquire);
    if orig_addr == 0 {
        return false;
    }
    let original: GetLocalAttachMatFn = unsafe { std::mem::transmute(orig_addr) };
    let ok = unsafe { original(out_local, child, use_bone) };
    if !ok || out_local.is_null() || child.is_null() {
        return ok;
    }
    let target = ACTIVE_PHONE_ENTITY.load(Ordering::Acquire);
    if target == 0 || child as usize != target {
        return ok;
    }
    if IN_ATTACH_PROCESS.with(Cell::get) == 0 {
        return ok;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(state) = DETOUR_STATE.get() {
            let offset = state.current_transform(crate::mono_ms());
            if !offset.is_zero() {
                unsafe {
                    apply_local_mat(&mut *out_local, offset);
                }
            }
        }
    }));
    ok
}

// ---------------------------------------------------------------------------
// High-level controller
// ---------------------------------------------------------------------------

pub(super) struct PhoneWeapon {
    phone_model: Option<u64>,
    hands: [Option<u64>; 2],
    exists: Option<u64>,
    model: Option<u64>,
    in_vehicle: Option<u64>,
    coords: Option<u64>,
    heading: Option<u64>,
    closest_ped: Option<u64>,
    is_dead: Option<u64>,
    is_human: Option<u64>,
    apply_damage: Option<u64>,
    apply_force: Option<u64>,
    resolve_entity: AtomicUsize,
    handles: Mutex<Vec<u64>>,
    installed: AtomicBool,
    was_active: AtomicBool,
}

impl PhoneWeapon {
    pub fn resolve(n: &Natives) -> Self {
        Self {
            phone_model: n.resolve("MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED"),
            hands: [
                n.resolve("ENTITY::_GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND"),
                n.resolve("ENTITY::_GET_ENTITY_ATTACHED_TO_PED_LEFT_HAND"),
            ],
            exists: n.resolve("ENTITY::DOES_ENTITY_EXIST"),
            model: n.resolve("ENTITY::GET_ENTITY_MODEL"),
            in_vehicle: n.resolve("PED::IS_PED_IN_ANY_VEHICLE"),
            coords: n.resolve("ENTITY::GET_ENTITY_COORDS"),
            heading: n.resolve("ENTITY::GET_ENTITY_HEADING"),
            closest_ped: n.resolve("PED::GET_CLOSEST_PED"),
            is_dead: n.resolve("ENTITY::IS_ENTITY_DEAD"),
            is_human: n.resolve("PED::IS_PED_HUMAN"),
            apply_damage: n.resolve("PED::APPLY_DAMAGE_TO_PED"),
            apply_force: n.resolve("ENTITY::APPLY_FORCE_TO_ENTITY_CENTER_OF_MASS"),
            resolve_entity: AtomicUsize::new(0),
            handles: Mutex::default(),
            installed: AtomicBool::new(false),
            was_active: AtomicBool::new(false),
        }
    }

    pub fn install(&self, host: Host, state: std::sync::Arc<WeaponState>) -> bool {
        let base = host.title_base();
        let img_size = host.title_image_size() as usize;
        if host.title_timestamp() != RETAIL_1021_TIMESTAMP || base == 0 {
            host.log(
                LogLevel::Warn,
                "iFruit phone weapon hooks unavailable (unsupported title build)",
            );
            return false;
        }
        if ATTACH_PROCESS_RVA + ATTACH_PROCESS_PROLOGUE.len() > img_size
            || GET_LOCAL_ATTACH_MAT_RVA + GET_LOCAL_ATTACH_MAT_PROLOGUE.len() > img_size
            || RESOLVE_ENTITY_RVA + RESOLVE_ENTITY_PROLOGUE.len() > img_size
        {
            return false;
        }
        let mut resolve_bytes = [0u8; RESOLVE_ENTITY_PROLOGUE.len()];
        if !host
            .memory()
            .read(base + RESOLVE_ENTITY_RVA, &mut resolve_bytes)
            || resolve_bytes != RESOLVE_ENTITY_PROLOGUE
        {
            host.log(
                LogLevel::Warn,
                "iFruit phone weapon: title bytes differ at ResolveEntity (+0x7ba630); hooks skipped",
            );
            return false;
        }
        let _ = DETOUR_STATE.set(state);

        let api = &host.raw().detours;
        let sites: [(usize, &[u8], usize, &AtomicUsize, &str); 2] = [
            (
                ATTACH_PROCESS_RVA,
                &ATTACH_PROCESS_PROLOGUE,
                detour_attach_process as *const () as usize,
                &ORIG_ATTACH_PROCESS,
                "AttachProcess (+0x64010)",
            ),
            (
                GET_LOCAL_ATTACH_MAT_RVA,
                &GET_LOCAL_ATTACH_MAT_PROLOGUE,
                detour_get_local_attach_mat as *const () as usize,
                &ORIG_GET_LOCAL_ATTACH_MAT,
                "GetLocalAttachMat (+0x4faa640)",
            ),
        ];

        for (rva, expected, detour, orig_slot, label) in sites {
            let desc = DetourDesc {
                size: DetourDesc::SIZE_V1_6,
                flags: 0,
                target: base + rva,
                expected: expected.as_ptr(),
                expected_len: expected.len(),
                detour,
                out_original: orig_slot.as_ptr(),
            };
            let mut handle = 0u64;
            let status = unsafe { (api.install)(api.ctx, &desc, &mut handle) };
            if status != HOOK_OK {
                host.log(
                    LogLevel::Warn,
                    &format!("iFruit phone weapon detour {label} failed ({status})"),
                );
                self.remove(host);
                return false;
            }
            self.handles.lock().unwrap().push(handle);
            host.log(
                LogLevel::Info,
                &format!("iFruit phone weapon detour staged at {label}"),
            );
        }

        self.resolve_entity
            .store(base + RESOLVE_ENTITY_RVA, Ordering::Release);
        self.installed.store(true, Ordering::Release);
        true
    }

    pub fn remove(&self, host: Host) {
        ACTIVE_PHONE_ENTITY.store(0, Ordering::Release);
        self.installed.store(false, Ordering::Release);
        self.resolve_entity.store(0, Ordering::Release);
        let api = &host.raw().detours;
        for handle in self.handles.lock().unwrap().drain(..).rev() {
            unsafe { (api.remove)(api.ctx, handle) };
        }
        ORIG_ATTACH_PROCESS.store(0, Ordering::Release);
        ORIG_GET_LOCAL_ATTACH_MAT.store(0, Ordering::Release);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &self,
        host: Host,
        bridge: &Bridge,
        ped: Option<Entity>,
        visible: bool,
        camera_mode: bool,
        cell_cam: bool,
    ) {
        let enabled = bridge.phone_weapon_enabled.load(Ordering::Relaxed);
        let hooked = self.installed.load(Ordering::Acquire);
        let stowing = bridge.stow_active.load(Ordering::Relaxed);
        let viewer = bridge.has_viewer();
        let active =
            enabled && hooked && visible && !camera_mode && !cell_cam && !stowing && viewer;
        let Some(ped) = ped.filter(|_| active) else {
            ACTIVE_PHONE_ENTITY.store(0, Ordering::Release);
            if self.was_active.swap(false, Ordering::Relaxed) {
                bridge.weapon.reset();
            }
            return;
        };

        let natives = host.natives();
        if self.is_in_vehicle(&natives, &ped) {
            ACTIVE_PHONE_ENTITY.store(0, Ordering::Release);
            if self.was_active.swap(false, Ordering::Relaxed) {
                bridge.weapon.reset();
            }
            return;
        }
        self.was_active.store(true, Ordering::Relaxed);

        let ptr = self
            .handset(&natives, &ped)
            .and_then(|handle| self.resolve_entity_ptr(&handle))
            .unwrap_or(0);
        ACTIVE_PHONE_ENTITY.store(ptr, Ordering::Release);

        if let Some((dir_x, dir_y, strength)) = bridge.weapon.take_pending_hit() {
            self.try_swing_hit(host, &natives, bridge, &ped, dir_x, dir_y, strength);
        }
    }

    fn resolve_entity_ptr(&self, handle: &Entity) -> Option<usize> {
        let addr = self.resolve_entity.load(Ordering::Acquire);
        if addr == 0 || *handle == [0, 0] {
            return None;
        }
        let func: ResolveEntityFn = unsafe { std::mem::transmute(addr) };
        let ptr = unsafe { func(handle) };
        (!ptr.is_null()).then_some(ptr as usize)
    }

    fn is_in_vehicle(&self, n: &Natives, ped: &Entity) -> bool {
        let Some(id) = self.in_vehicle else {
            return false;
        };
        unsafe { n.call::<1>(id, &[ped[0], ped[1], 0, 0, 0]) }.is_some_and(|r| r[0] as u8 != 0)
    }

    fn handset(&self, n: &Natives, ped: &Entity) -> Option<Entity> {
        let phone_model = self.phone_model?;
        let exists = self.exists?;
        let get_model = self.model?;
        unsafe {
            let model = n.call::<1>(phone_model, ped)?[0] as u32;
            if model == 0 {
                return None;
            }
            self.hands.iter().flatten().find_map(|&hand| {
                let entity = n.call::<2>(hand, ped)?;
                (entity != [0, 0]
                    && n.call::<1>(exists, &entity)?[0] as u8 != 0
                    && n.call::<1>(get_model, &entity)?[0] as u32 == model)
                    .then_some(entity)
            })
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn try_swing_hit(
        &self,
        host: Host,
        n: &Natives,
        bridge: &Bridge,
        ped: &Entity,
        dir_x: f32,
        dir_y: f32,
        strength: f32,
    ) {
        let (Some(coords_id), Some(heading_id), Some(closest_id)) =
            (self.coords, self.heading, self.closest_ped)
        else {
            return;
        };
        let Some(player_pos_raw) = (unsafe { n.call::<2>(coords_id, &[ped[0], ped[1], 1]) }) else {
            return;
        };
        let Some(heading_raw) = (unsafe { n.call::<1>(heading_id, ped) }) else {
            return;
        };
        let [px, py, pz] = unpack_v3(player_pos_raw);
        let heading_rad = f32::from_bits(heading_raw[0] as u32).to_radians();
        // GTA heading 0° faces +Y (North); positive heading rotates CCW toward -X.
        let fx = -heading_rad.sin();
        let fy = heading_rad.cos();
        let rx = fy;
        let ry = -fx;

        let center = pack_v3(px + fx * 1.15, py + fy * 1.15, pz);
        let mut target: Entity = [0, 0];
        let found = unsafe {
            n.call::<1>(
                closest_id,
                &[
                    center[0],
                    center[1],
                    u64::from(2.2f32.to_bits()),
                    1,
                    1,
                    target.as_mut_ptr() as u64,
                    0,
                    0,
                    1,
                    0,
                ],
            )
        }
        .is_some_and(|r| r[0] as u8 != 0);

        if !found || target == [0, 0] || target == *ped {
            return;
        }
        if let Some(exists_id) = self.exists
            && !unsafe { n.call::<1>(exists_id, &target) }.is_some_and(|r| r[0] as u8 != 0)
        {
            return;
        }
        if let Some(dead_id) = self.is_dead
            && unsafe { n.call::<1>(dead_id, &target) }.is_some_and(|r| r[0] as u8 != 0)
        {
            return;
        }
        if let Some(human_id) = self.is_human
            && !unsafe { n.call::<1>(human_id, &target) }.is_some_and(|r| r[0] as u8 != 0)
        {
            return;
        }
        let Some(target_pos_raw) = (unsafe { n.call::<2>(coords_id, &[target[0], target[1], 1]) })
        else {
            return;
        };
        let [tx, ty, tz] = unpack_v3(target_pos_raw);
        let vx = tx - px;
        let vy = ty - py;
        let vz = tz - pz;
        let dist = (vx * vx + vy * vy + vz * vz).sqrt();
        if !dist.is_finite() || dist > 2.5 || dist < 1e-4 {
            return;
        }
        let dot = (vx * fx + vy * fy) / dist;
        if dot <= 0.15 {
            return;
        }

        let damage = (12.0 + 23.0 * strength).round() as i32;
        if let Some(dmg_id) = self.apply_damage {
            unsafe {
                let _ = n.call_void(
                    dmg_id,
                    &[
                        target[0],
                        target[1],
                        u64::from(damage as u32),
                        1,
                        ped[0],
                        ped[1],
                        0,
                        0,
                    ],
                );
            }
        }
        if let Some(force_id) = self.apply_force {
            let mag = 22.0 + 33.0 * strength;
            let ix = (fx * 0.75 + rx * dir_x * 0.65) * mag;
            let iy = (fy * 0.75 + ry * dir_x * 0.65) * mag;
            let iz = (0.25 + dir_y.max(0.0) * 0.25) * mag;
            let f = pack_v3(ix, iy, iz);
            // Retail 1.0.2.1 handler reads force from [rax+0x18..0x28] and flags at +0x30/+0x38/+0x40.
            unsafe {
                let _ = n.call_void(force_id, &[target[0], target[1], 1, f[0], f[1], 0, 0, 1, 0]);
            }
        }
        let _ = bridge.weapon_hits.send(strength);
        host.log(
            LogLevel::Info,
            &format!(
                "iFruit phone weapon hit (dist={dist:.2}m, dmg={damage}, strength={strength:.2})"
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v3_pack_unpack_roundtrip() {
        let cells = pack_v3(-123.5, 456.25, -7.75);
        let [x, y, z] = unpack_v3(cells);
        assert_eq!((x, y, z), (-123.5, 456.25, -7.75));
    }

    #[test]
    fn weapon_state_ignores_non_finite_and_enforces_cooldown() {
        let state = WeaponState::new();
        assert!(!state.update_motion(1000, f32::NAN, 0.0, 0.0, true, 1.0, 0.0, 0.8));
        assert!(state.take_pending_hit().is_none());

        assert!(state.update_motion(1000, 0.4, -0.2, 0.3, true, 1.0, 0.0, 0.8));
        assert!(!state.update_motion(1200, 0.4, -0.2, 0.3, true, -1.0, 0.0, 0.9));
        let hit = state.take_pending_hit().unwrap();
        assert!((hit.0 - 1.0).abs() < 1e-5);
        assert!((hit.2 - 0.8).abs() < 1e-5);
        assert!(state.take_pending_hit().is_none());

        assert!(state.update_motion(
            1000 + SWING_COOLDOWN_MS,
            0.2,
            0.0,
            0.0,
            true,
            -1.0,
            0.0,
            0.6
        ));
        assert!(state.take_pending_hit().is_some());
    }

    #[test]
    fn weapon_state_decays_to_zero_after_idle() {
        let state = WeaponState::new();
        assert!(!state.update_motion(1000, 0.8, 0.5, 0.4, false, 0.0, 0.0, 0.0));
        let hold = state.current_transform(1350);
        assert!(hold.yaw > 0.4 && hold.dx > 0.04);
        let mid = state.current_transform(1550);
        assert!(mid.yaw > 0.1 && mid.yaw < hold.yaw);
        let gone = state.current_transform(1700);
        assert!(gone.is_zero());
    }

    #[test]
    fn swing_arc_overlays_translation_and_whip() {
        let state = WeaponState::new();
        assert!(state.update_motion(2000, 0.0, 0.0, 0.0, true, 1.0, 0.0, 1.0));
        let peak = state.current_transform(2000 + SWING_DURATION_MS / 2);
        assert!(peak.dy > 0.2);
        assert!(peak.dx > 0.24);
        assert!(peak.yaw < -0.9);
        let done = state.current_transform(2000 + SWING_DURATION_MS + 10);
        assert!(done.is_zero());
    }

    #[test]
    fn apply_local_mat_preserves_w_lanes_and_orthonormality() {
        let mut mat = [
            1.0, 0.0, 0.0, 11.0, //
            0.0, 1.0, 0.0, 22.0, //
            0.0, 0.0, 1.0, 33.0, //
            0.5, -0.25, 0.75, 44.0,
        ];
        apply_local_mat(
            &mut mat,
            LocalOffset {
                dx: 0.1,
                dy: 0.2,
                dz: -0.05,
                yaw: 0.5,
                pitch: -0.3,
                roll: 0.4,
            },
        );
        assert_eq!([mat[3], mat[7], mat[11], mat[15]], [11.0, 22.0, 33.0, 44.0]);
        assert!((mat[12] - 0.6).abs() < 1e-6);
        assert!((mat[13] + 0.05).abs() < 1e-6);
        assert!((mat[14] - 0.7).abs() < 1e-6);

        // Verify basis rows stay unit length and mutually orthogonal.
        let r0 = [mat[0], mat[1], mat[2]];
        let r1 = [mat[4], mat[5], mat[6]];
        let r2 = [mat[8], mat[9], mat[10]];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        assert!((dot(r0, r0) - 1.0).abs() < 1e-5);
        assert!((dot(r1, r1) - 1.0).abs() < 1e-5);
        assert!((dot(r2, r2) - 1.0).abs() < 1e-5);
        assert!(dot(r0, r1).abs() < 1e-5);
        assert!(dot(r0, r2).abs() < 1e-5);
        assert!(dot(r1, r2).abs() < 1e-5);
    }
}
