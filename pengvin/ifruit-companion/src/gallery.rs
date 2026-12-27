//! In the title's native single-photo viewer, handle only the two header
//! buttons and sideways swipes. Leave the grid, sheets and storage to the game.
//!
//! Older builds show a placeholder card instead of the working album.
//!
//! The phone camera saves its photos as `GA8…` records beside the save (each an `ASAV` header
//! holding a square JPEG), with a grey placeholder card on older builds.
//! While that placeholder is on the phone screen the mod paints the newest photo over
//! it (the title's own picture for the in-game phone, and the frames sent to the app), and lets
//! the finger browse every photo the phone has taken:
//!
//! - tap the card: open the photo full screen; tap again: back to the card
//! - swipe left / right: next / previous photo (newest first), in the card or full screen
//!
//! The placeholder has no widgets for any of that, so the touches on this screen are
//! taken by [`Gallery::touch`] instead of the widget touch layer.

use crate::cues::Cue;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime};

use pengvin_mod::Host;
use pengvin_mod::screens::ScreenPoint;

/// The placeholder box on the 512x1024 phone screen: (x, y, width, height).
pub const RECT: (u32, u32, u32, u32) = (34, 43, 444, 501);
const PW: usize = 444;
const PH: usize = 501;
const SCREEN_W: usize = 512;
const SCREEN_H: usize = 1024;
/// Where the square photo sits in the full-screen view.
const FULL_SIDE: usize = SCREEN_W;
const FULL_Y: usize = (SCREEN_H - FULL_SIDE) / 2;
/// The full-screen view's background.
const BG: [u8; 4] = [10, 10, 16, 255];

/// The colours of the empty card: the grey placeholder and the card's white beside it.
const GREY: [u8; 3] = [193, 196, 201];
const WHITE: [u8; 3] = [250, 250, 250];
const TOLERANCE: u8 = 12;
/// How long after a placeholder read the gallery still counts as on screen.
const SEEN_MS: u64 = 800;

struct Photo {
    path: PathBuf,
    stamp: (u128, u64),
}

struct Decoded {
    stamp: (u128, u64),
    /// The photo fitted to the card box.
    card: Vec<u8>,
    /// The photo as a square at screen width (for the full-screen view).
    full: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Gallery {
    route: u32,
    // Only the counter is sampled. A different picture invalidates the gesture.
    counter: Option<u64>,
    revision: u64,
    photos: Vec<Photo>,
    checked_ms: u64,
    /// 0 = newest.
    index: usize,
    fullscreen: bool,
    /// When the title last drew the gallery placeholder.
    last_seen_ms: u64,
    finger: Finger,
    decoded: Option<Decoded>,
    /// (handle, index, fullscreen, newest stamp) of the paint that is registered.
    painted: Option<(u64, usize, bool, (u128, u64))>,
}

#[derive(Default)]
enum Finger {
    #[default]
    Up,
    Down {
        x: f32,
        y: f32,
        dragged: bool,
    },
    // Keep consuming this contact through lift, even after the title changes page.
    Interrupted,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Touch {
    Outside,
    Handled,
    Changed(Cue),
    Native(Action, u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Older,
    Newer,
    Back,
    Options,
}

impl Action {
    pub(crate) fn key(self) -> (u8, Cue) {
        match self {
            Self::Older => (0x27, Cue::Move),
            Self::Newer => (0x25, Cue::Move),
            Self::Back => (0x1b, Cue::Back),
            Self::Options => (b'F', Cue::Select),
        }
    }
}

pub(crate) struct Press {
    pub action: Action,
    pub revision: u64,
    pub socket: Option<u64>,
    pub at: Instant,
}

fn header(x: f32, y: f32) -> Option<Action> {
    let x = x * SCREEN_W as f32;
    let y = y * SCREEN_H as f32;
    if !(12.0..72.0).contains(&y) {
        return None;
    }
    if (6.0..66.0).contains(&x) {
        Some(Action::Back)
    } else if (446.0..506.0).contains(&x) {
        Some(Action::Options)
    } else {
        None
    }
}

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

fn saves_dir_from(xdg_data_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    if let Some(data) = xdg_data_home.filter(|s| !s.is_empty()) {
        let path = Path::new(data).join("PengVIn/saves");
        if path.is_dir() {
            return Some(path);
        }
    }
    if let Some(home) = home.filter(|s| !s.is_empty()) {
        let path = Path::new(home).join(".local/share/PengVIn/saves");
        if path.is_dir() {
            return Some(path);
        }
    }
    None
}

fn saves_dir() -> Option<PathBuf> {
    let xdg = std::env::var("XDG_DATA_HOME").ok();
    let home = std::env::var("HOME").ok();
    saves_dir_from(xdg.as_deref(), home.as_deref())
}

/// Metadata returned by `GET /api/gallery`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PhotoMeta {
    pub name: String,
    pub mtime: u64,
    pub size: u64,
}

/// Validates a Snapmatic save record name (`GA8...` or `GA411...` with digits/underscores only).
pub fn is_valid_photo_name(name: &str) -> bool {
    let suffix = if let Some(rest) = name.strip_prefix("GA411") {
        rest
    } else if let Some(rest) = name.strip_prefix("GA8") {
        rest
    } else {
        return false;
    };
    !suffix.is_empty()
        && suffix.len() <= 48
        && suffix.bytes().all(|b| b.is_ascii_digit() || b == b'_')
}

/// Extracts the embedded JPEG payload from a `GA8*` / `GA411*` save record.
pub fn extract_jpeg(bytes: &[u8]) -> Option<&[u8]> {
    let start = bytes.windows(3).position(|w| w == [0xff, 0xd8, 0xff])?;
    let tail = &bytes[start..];
    if tail.len() < 64 {
        return None;
    }
    let end = tail
        .windows(2)
        .rposition(|w| w == [0xff, 0xd9])
        .map_or(tail.len(), |pos| pos + 2);
    if !(64..=4 * 1024 * 1024).contains(&end) {
        return None;
    }
    Some(&tail[..end])
}

/// Every phone photo, newest first.
fn list_photos_in(saves: &Path) -> Vec<Photo> {
    let mut photos = Vec::new();
    for title in fs::read_dir(saves).into_iter().flatten().flatten() {
        let storage = title.path().join("storage");
        let Ok(entries) = fs::read_dir(&storage) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !is_valid_photo_name(name) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            photos.push(Photo {
                path: entry.path(),
                stamp: (modified, meta.len()),
            });
        }
    }
    // Newest first; the path breaks ties (the record's own name carries its sequence number).
    photos.sort_by(|a, b| {
        b.stamp
            .0
            .cmp(&a.stamp.0)
            .then_with(|| b.stamp.1.cmp(&a.stamp.1))
            .then_with(|| b.path.cmp(&a.path))
    });
    photos
}

/// Every phone photo, newest first.
fn list_photos() -> Vec<Photo> {
    let Some(saves) = saves_dir() else {
        return Vec::new();
    };
    list_photos_in(&saves)
}

fn api_list_from(photos: &[Photo]) -> Vec<PhotoMeta> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for photo in photos {
        let Some(name) = photo.path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !seen.insert(name.to_owned()) {
            continue;
        }
        out.push(PhotoMeta {
            name: name.to_owned(),
            mtime: (photo.stamp.0 / 1_000_000_000) as u64,
            size: photo.stamp.1,
        });
        if out.len() >= 200 {
            break;
        }
    }
    out
}

fn api_read_jpeg_from(photos: &[Photo], name: &str) -> Option<Vec<u8>> {
    if !is_valid_photo_name(name) {
        return None;
    }
    let photo = photos
        .iter()
        .find(|p| p.path.file_name().and_then(|n| n.to_str()) == Some(name))?;
    let meta = fs::metadata(&photo.path).ok()?;
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(&photo.path).ok()?;
    extract_jpeg(&bytes).map(|slice| slice.to_vec())
}

/// Lists up to 200 Snapmatic photos for `GET /api/gallery` (newest first, deduplicated).
pub fn api_list() -> Vec<PhotoMeta> {
    api_list_from(&list_photos())
}

/// Reads the JPEG bytes for one validated Snapmatic photo name.
pub fn api_read_jpeg(name: &str) -> Option<Vec<u8>> {
    if !is_valid_photo_name(name) {
        return None;
    }
    api_read_jpeg_from(&list_photos(), name)
}

/// Decodes a GA8/GA411 record's JPEG into the card (covered and centred) and the square full image.
fn decode_photo(path: &Path) -> Option<(Vec<u8>, Vec<u8>)> {
    let bytes = fs::read(path).ok()?;
    let jpeg = extract_jpeg(&bytes)?;
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let (w, h) = (img.width().max(1), img.height().max(1));
    // Card: scale to cover 444x501 and centre-crop.
    let scale = ((PW as f32) / (w as f32)).max((PH as f32) / (h as f32));
    let sw = ((w as f32 * scale).ceil() as u32).max(PW as u32);
    let sh = ((h as f32 * scale).ceil() as u32).max(PH as u32);
    let scaled = image::imageops::resize(&img, sw, sh, image::imageops::FilterType::Triangle);
    let cx = (sw as usize).saturating_sub(PW) / 2;
    let cy = (sh as usize).saturating_sub(PH) / 2;
    let card = image::imageops::crop_imm(&scaled, cx as u32, cy as u32, PW as u32, PH as u32)
        .to_image()
        .into_raw();
    let full = image::imageops::resize(
        &img,
        FULL_SIDE as u32,
        FULL_SIDE as u32,
        image::imageops::FilterType::Triangle,
    )
    .into_raw();
    Some((card, full))
}

impl Gallery {
    fn newest_stamp(&self) -> (u128, u64) {
        self.photos.first().map_or((0, 0), |p| p.stamp)
    }

    /// Checks whether a photo listing refresh is due (at most once a second).
    fn needs_refresh(&self, now: u64) -> bool {
        self.checked_ms == 0 || now.saturating_sub(self.checked_ms) >= 1000
    }

    /// Stores a photo list fetched off-lock.
    fn apply_photos(&mut self, now: u64, photos: Vec<Photo>) {
        self.checked_ms = now;
        let same = photos.len() == self.photos.len()
            && photos
                .iter()
                .zip(&self.photos)
                .all(|(a, b)| a.stamp == b.stamp && a.path == b.path);
        if !same {
            self.interrupt();
            if photos.is_empty() {
                self.reset_view();
            }
            self.photos = photos;
            self.decoded = None;
            self.painted = None;
            if self.index >= self.photos.len() {
                self.index = self.photos.len().saturating_sub(1);
            }
        }
    }

    /// Returns `(path, stamp)` if the photo at the current index needs decoding off-lock.
    fn decode_request(&self) -> Option<(PathBuf, (u128, u64))> {
        let index = self.index.min(self.photos.len().checked_sub(1)?);
        let photo = &self.photos[index];
        let need = self.decoded.as_ref().is_none_or(|d| d.stamp != photo.stamp);
        need.then(|| (photo.path.clone(), photo.stamp))
    }

    /// The whole 512x1024 full-screen view: dark background, photo centred.
    fn fullscreen_frame(&self) -> Option<Vec<u8>> {
        let decoded = self.decoded.as_ref()?;
        let mut frame = vec![0u8; SCREEN_W * SCREEN_H * 4];
        frame.as_chunks_mut::<4>().0.fill(BG);
        let row_bytes = FULL_SIDE * 4;
        for y in 0..FULL_SIDE {
            let src = y * row_bytes;
            let dst = ((FULL_Y + y) * SCREEN_W) * 4;
            frame[dst..dst + row_bytes].copy_from_slice(&decoded.full[src..src + row_bytes]);
        }
        Some(frame)
    }

    fn reset_view(&mut self) {
        if self.fullscreen || self.index != 0 {
            self.fullscreen = false;
            self.index = 0;
            self.painted = None;
        }
    }
}

fn near(src: &[u8], x: usize, y: usize, want: [u8; 3]) -> bool {
    let o = (y * SCREEN_W + x) * 4;
    let tol = i32::from(TOLERANCE);
    (0..3).all(|c| (i32::from(src[o + c]) - i32::from(want[c])).abs() <= tol)
}

fn is_placeholder(src: &[u8]) -> bool {
    src.len() == SCREEN_W * SCREEN_H * 4
        && near(src, 100, 200, GREY)
        && near(src, 400, 400, GREY)
        && near(src, 256, 620, WHITE)
}

// Native portrait viewer, title 1.0.2.1. Require the white margins,
// blue chevron and three dots, plus digits on both sides of the slash.
// The options sheet dims this header and must keep its own touch handling.
fn viewer(src: &[u8]) -> Option<u64> {
    if src.len() != SCREEN_W * SCREEN_H * 4
        || ![(97, 42), (415, 42), (240, 177), (260, 856)]
            .into_iter()
            .all(|(x, y)| near(src, x, y, WHITE))
    {
        return None;
    }
    let pixel = |x: usize, y: usize| {
        let i = (y * SCREEN_W + x) * 4;
        &src[i..i + 3]
    };
    let blue = |x: usize, y: usize| {
        (x - 1..=x + 1).any(|u| {
            let rgb = pixel(u, y);
            rgb[2] > 200 && rgb[0] < 130 && rgb[1] > 60 && rgb[1] < 205
        })
    };
    if ![
        (38, 32),
        (30, 42),
        (37, 50),
        (466, 42),
        (476, 42),
        (486, 42),
    ]
    .into_iter()
    .all(|(x, y)| blue(x, y))
    {
        return None;
    }
    let dark = |x, y| pixel(x, y).iter().all(|&v| v < 136);
    // The variable-width numbers can move the slash either way.
    let slash = (240..=270).any(|x| {
        dark(x + 2, 34)
            && dark(x, 42)
            && dark(x - 2, 50)
            && (x - 7..=x - 5).all(|u| !dark(u, 42))
            && (x + 5..=x + 7).all(|u| !dark(u, 42))
            && (x - 33..x - 8).any(|u| dark(u, 35) || dark(u, 49))
            && (x + 9..x + 34).any(|u| dark(u, 35) || dark(u, 49))
    });
    if !slash {
        return None;
    }
    let mut counter = 0u64;
    for y in [33, 37, 41, 45, 49] {
        for x in 210..302 {
            counter = counter.rotate_left(5) ^ u64::from(dark(x, y));
        }
    }
    Some(counter)
}

fn points() -> [ScreenPoint; 2] {
    [
        ScreenPoint {
            x: 100,
            y: 200,
            colour: GREY,
            tolerance: TOLERANCE,
        },
        ScreenPoint {
            x: 400,
            y: 400,
            colour: GREY,
            tolerance: TOLERANCE,
        },
    ]
}

/// Refreshes the photo list and decodes the selected photo off-lock on the encoder thread.
fn refresh_and_decode_off_lock(gallery: &Mutex<Gallery>, now: u64, route: Option<u32>) {
    let need_refresh = {
        let mut g = gallery.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(route) = route {
            g.observe(route, now, None);
        }
        g.needs_refresh(now)
    };
    if need_refresh {
        let photos = list_photos();
        gallery
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .apply_photos(now, photos);
    }
    let request = {
        let g = gallery.lock().unwrap_or_else(|e| e.into_inner());
        if g.last_seen_ms == 0 || now.saturating_sub(g.last_seen_ms) > SEEN_MS {
            None
        } else {
            g.decode_request()
        }
    };
    if let Some((path, stamp)) = request
        && let Some((card, full)) = decode_photo(&path)
    {
        let mut g = gallery.lock().unwrap_or_else(|e| e.into_inner());
        if g.photos
            .get(g.index.min(g.photos.len().saturating_sub(1)))
            .is_some_and(|p| p.stamp == stamp)
        {
            g.decoded = Some(Decoded { stamp, card, full });
        }
    }
}

/// Ensures the currently selected Gallery photo is decoded on the encoder thread so touch
/// switches update the in-game paint even when the title screen is static.
pub fn prepare_if_needed(gallery: &Mutex<Gallery>) {
    let now = now_ms();
    let active = {
        let g = gallery.lock().unwrap_or_else(|e| e.into_inner());
        g.counter.is_none() && g.last_seen_ms != 0 && now.saturating_sub(g.last_seen_ms) <= SEEN_MS
    };
    if active {
        refresh_and_decode_off_lock(gallery, now, None);
    }
}

/// Return true only for pixels produced on this frame. The reusable
/// destination can still contain the previous photo after a failed decode.
pub fn overlay(gallery: &Mutex<Gallery>, route: u32, src: &[u8], dst: &mut Vec<u8>) -> bool {
    if !is_placeholder(src) {
        let counter = viewer(src);
        let mut g = gallery.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(counter) = counter {
            g.observe(route, now_ms(), Some(counter));
        } else if g.last_seen_ms != 0 {
            g.leave();
        }
        return false;
    }
    refresh_and_decode_off_lock(gallery, now_ms(), Some(route));
    gallery
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .composite(src, dst)
}

impl Gallery {
    fn composite(&self, src: &[u8], dst: &mut Vec<u8>) -> bool {
        let Some(photo) = self.photos.get(self.index) else {
            return false;
        };
        let Some(decoded) = self.decoded.as_ref().filter(|d| d.stamp == photo.stamp) else {
            return false;
        };
        if self.fullscreen {
            if let Some(frame) = self.fullscreen_frame() {
                dst.clear();
                dst.extend_from_slice(&frame);
            }
        } else {
            dst.clear();
            dst.extend_from_slice(src);
            let (x0, y0, ..) = RECT;
            for row in 0..PH {
                let s = row * PW * 4;
                let d = ((y0 as usize + row) * SCREEN_W + x0 as usize) * 4;
                dst[d..d + PW * 4].copy_from_slice(&decoded.card[s..s + PW * 4]);
            }
        }
        true
    }

    fn interrupt(&mut self) {
        if matches!(self.finger, Finger::Down { .. }) {
            self.finger = Finger::Interrupted;
        }
    }

    pub(crate) fn cancel_touch(&mut self) {
        self.finger = Finger::Up;
    }

    fn current(&self, route: u32, now: u64) -> bool {
        self.route == route
            && self.last_seen_ms != 0
            && now.saturating_sub(self.last_seen_ms) <= SEEN_MS
    }

    pub(crate) fn active(&self, route: u32) -> bool {
        self.current(route, now_ms()) && (self.counter.is_some() || !self.photos.is_empty())
    }

    pub(crate) fn accepts(&self, route: u32, press: &Press, now: Instant) -> bool {
        self.counter.is_some()
            && self.revision == press.revision
            && self.active(route)
            && now.saturating_duration_since(press.at) < std::time::Duration::from_millis(150)
    }

    fn leave(&mut self) {
        self.counter = None;
        self.revision = self.revision.wrapping_add(1);
        self.last_seen_ms = 0;
        self.interrupt();
        self.reset_view();
    }

    fn observe(&mut self, route: u32, now: u64, counter: Option<u64>) {
        if !self.current(route, now) || self.counter != counter {
            self.leave();
        }
        self.counter = counter;
        self.route = route;
        self.last_seen_ms = now;
    }

    /// A manual Back first dismisses our own overlay. The next Back belongs to the title.
    pub(crate) fn back(&mut self, route: u32) -> bool {
        if !self.current(route, now_ms()) || !self.fullscreen {
            return false;
        }
        self.fullscreen = false;
        self.painted = None;
        true
    }

    pub(crate) fn touch(&mut self, route: u32, x: f32, y: f32, down: bool, start: bool) -> Touch {
        if !self.active(route) {
            if matches!(self.finger, Finger::Up) {
                return Touch::Outside;
            }
            self.interrupt();
        }
        if down {
            match &mut self.finger {
                Finger::Up if start => {
                    self.finger = Finger::Down {
                        x,
                        y,
                        dragged: false,
                    }
                }
                Finger::Up => self.finger = Finger::Interrupted,
                Finger::Down {
                    x: sx,
                    y: sy,
                    dragged,
                } => {
                    *dragged |= (x - *sx).abs() >= 0.10 || (y - *sy).abs() >= 0.10;
                }
                Finger::Interrupted => {}
            }
            return Touch::Handled;
        }
        let Finger::Down {
            x: sx,
            y: sy,
            dragged,
        } = std::mem::take(&mut self.finger)
        else {
            return Touch::Handled;
        };
        let (dx, dy) = (x - sx, y - sy);
        let swipe = dx.abs() >= 0.12 && dx.abs() > 2.0 * dy.abs();
        let tap = !dragged && dx.abs() < 0.10 && dy.abs() < 0.10;
        if self.counter.is_some() {
            let action = if swipe && (0.22..0.78).contains(&sy) {
                if dx < 0.0 {
                    Action::Older
                } else {
                    Action::Newer
                }
            } else if tap
                && let Some(hit) = header(sx, sy)
                && header(x, y) == Some(hit)
            {
                hit
            } else {
                return Touch::Handled;
            };
            return Touch::Native(action, self.revision);
        }
        let cue = if swipe {
            if dx < 0.0 && self.index + 1 < self.photos.len() {
                self.index += 1;
            } else if dx > 0.0 && self.index > 0 {
                self.index -= 1;
            } else {
                return Touch::Handled;
            }
            self.decoded = None;
            Cue::Move
        } else if tap {
            if self.fullscreen {
                self.fullscreen = false;
                Cue::Back
            } else if self.decoded.is_some() && on_card(sx, sy) && on_card(x, y) {
                self.fullscreen = true;
                Cue::Select
            } else {
                return Touch::Handled;
            }
        } else {
            return Touch::Handled;
        };
        self.painted = None;
        Touch::Changed(cue)
    }
}

fn on_card(x: f32, y: f32) -> bool {
    let x = x * SCREEN_W as f32;
    let y = y * SCREEN_H as f32;
    (RECT.0 as f32..(RECT.0 + RECT.2) as f32).contains(&x)
        && (RECT.1 as f32..(RECT.1 + RECT.3) as f32).contains(&y)
}

/// Keeps the title's Gallery screen painted with the photo the finger is on (`paint_when` makes
/// it come and go with the placeholder card). Non-blocking on the script thread: never performs
/// filesystem scans or JPEG decoding here.
pub fn paint_if_needed(gallery: &Mutex<Gallery>, route: u32, host: &Host, handle: u64) {
    let now = now_ms();
    let Ok(mut g) = gallery.try_lock() else {
        return;
    };
    if g.counter.is_some() || g.last_seen_ms == 0 {
        return;
    }
    if !g.current(route, now) {
        g.leave();
        return;
    }
    if g.photos.is_empty() {
        return;
    }
    let index = g.index.min(g.photos.len() - 1);
    let want_stamp = g.photos[index].stamp;
    let fullscreen = g.fullscreen;
    let key = (handle, index, fullscreen, g.newest_stamp());
    if g.painted == Some(key) {
        return;
    }
    if !g.decoded.as_ref().is_some_and(|d| d.stamp == want_stamp) {
        return;
    }
    let (rect, pixels) = if fullscreen {
        (
            (0u32, 0u32, SCREEN_W as u32, SCREEN_H as u32),
            g.fullscreen_frame().unwrap_or_default(),
        )
    } else {
        (
            RECT,
            g.decoded
                .as_ref()
                .map(|d| d.card.clone())
                .unwrap_or_default(),
        )
    };
    drop(g);
    let points = points();
    let (x, y, w, h) = rect;
    if host
        .screens()
        .paint_when(handle, 0, (x, y, w, h), &pixels, 0, &points, 2)
        && let Ok(mut g) = gallery.try_lock()
        && g.index.min(g.photos.len().saturating_sub(1)) == index
        && g.fullscreen == fullscreen
    {
        g.painted = Some(key);
    }
}

#[cfg(test)]
pub(crate) fn native_photo(bridge: &crate::Bridge, counter: u64) {
    bridge
        .gallery
        .lock()
        .unwrap()
        .observe(1, now_ms(), Some(counter));
}

#[cfg(test)]
pub(crate) fn seed(bridge: &crate::Bridge) {
    *bridge.gallery.lock().unwrap() = tests::sample();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_counter_needs_both_controls_and_an_undimmed_page() {
        let mut rgba = vec![250; SCREEN_W * SCREEN_H * 4];
        let dot = |pixels: &mut [u8], x: usize, y: usize, rgb: [u8; 3]| {
            let pos = (y * SCREEN_W + x) * 4;
            pixels[pos..pos + 3].copy_from_slice(&rgb);
        };
        for (x, y) in [
            (38, 32),
            (30, 42),
            (37, 50),
            (466, 42),
            (476, 42),
            (486, 42),
        ] {
            dot(&mut rgba, x, y, [3, 120, 250]);
        }
        assert_eq!(viewer(&rgba), None);
        for (x, y) in [(255, 34), (253, 42), (251, 50), (236, 35), (269, 49)] {
            dot(&mut rgba, x, y, [20; 3]);
        }
        let original = viewer(&rgba).unwrap();
        dot(&mut rgba, 235, 41, [20; 3]);
        assert_ne!(viewer(&rgba).unwrap(), original);
        dot(&mut rgba, 97, 42, [175; 3]);
        assert_eq!(viewer(&rgba), None);
    }

    #[test]
    fn native_swipes_and_header_taps_stay_with_the_shown_photo() {
        let mut g = Gallery::default();
        g.observe(1, now_ms(), Some(12));
        for (x, y, end, action) in [
            (0.8, 0.5, 0.2, Action::Older),
            (0.2, 0.5, 0.8, Action::Newer),
            (0.07, 0.04, 0.07, Action::Back),
            (0.93, 0.04, 0.93, Action::Options),
        ] {
            g.touch(1, x, y, true, true);
            assert_eq!(
                g.touch(1, end, y, false, false),
                Touch::Native(action, g.revision)
            );
        }
        g.touch(1, 0.75, 0.5, true, true);
        g.observe(1, now_ms(), Some(13));
        assert_eq!(g.touch(1, 0.2, 0.5, false, false), Touch::Handled);
        for (x, y, end) in [(0.5, 0.5, 0.5), (0.7, 0.04, 0.2), (0.88, 0.04, 0.82)] {
            g.touch(1, x, y, true, true);
            assert_eq!(g.touch(1, end, y, false, false), Touch::Handled);
        }
    }

    pub(super) fn sample() -> Gallery {
        let mut g = Gallery::default();
        g.apply_photos(
            1,
            (1..=2)
                .map(|i| Photo {
                    path: PathBuf::from(format!("GA8{i}")),
                    stamp: (i, 0),
                })
                .collect(),
        );
        g.observe(1, now_ms(), None);
        g.decoded = Some(Decoded {
            stamp: (1, 0),
            card: vec![0; PW * PH * 4],
            full: vec![0; FULL_SIDE * FULL_SIDE * 4],
        });
        g
    }

    #[test]
    fn photo_changes_are_the_only_gestures_with_feedback() {
        let mut g = sample();
        let mut drag = |from, to| {
            assert_eq!(g.touch(1, from, 0.35, true, true), Touch::Handled);
            g.touch(1, to, 0.35, false, false)
        };
        assert_eq!(drag(0.02, 0.02), Touch::Handled);
        assert_eq!(drag(0.04, 0.10), Touch::Handled);
        assert_eq!(drag(0.2, 0.7), Touch::Handled);
        assert_eq!(drag(0.5, 0.5), Touch::Changed(Cue::Select));
        assert_eq!(drag(0.8, 0.3), Touch::Changed(Cue::Move));
        assert_eq!(drag(0.8, 0.3), Touch::Handled);
        assert_eq!(drag(0.5, 0.5), Touch::Changed(Cue::Back));
        assert_eq!(drag(0.3, 0.8), Touch::Changed(Cue::Move));
        assert_eq!(g.index, 0);
        assert!(!g.fullscreen);
    }

    #[test]
    fn an_interrupted_photo_touch_cannot_open_or_leak_into_another_page() {
        let mut g = sample();
        assert_eq!(g.touch(1, 0.5, 0.3, true, true), Touch::Handled);
        g.leave();
        assert_eq!(g.touch(1, 0.4, 0.3, true, true), Touch::Handled);
        assert_eq!(g.touch(1, 0.4, 0.3, false, false), Touch::Handled);
        assert_eq!(g.touch(1, 0.4, 0.3, true, true), Touch::Outside);
        g.observe(1, now_ms(), None);
        g.touch(1, 0.5, 0.3, true, true);
        g.observe(2, now_ms(), None);
        assert_eq!(g.touch(2, 0.5, 0.3, false, false), Touch::Handled);
        assert!(!g.fullscreen);
        assert_eq!(g.touch(1, 0.5, 0.3, true, true), Touch::Outside);
        g.touch(2, 0.5, 0.3, true, true);
        g.apply_photos(2, vec![]);
        assert_eq!(g.touch(2, 0.5, 0.3, false, false), Touch::Handled);
        assert!(!g.fullscreen);
    }

    #[test]
    fn a_drag_returning_to_its_start_or_started_on_another_screen_is_not_a_tap() {
        let mut g = sample();
        for start in [true, false] {
            g.touch(1, 0.3, 0.3, true, start);
            g.touch(1, 0.8, 0.3, true, false);
            assert_eq!(
                g.touch(1, if start { 0.3 } else { 0.8 }, 0.3, false, false),
                Touch::Handled
            );
            assert!(!g.fullscreen);
            assert_eq!(g.index, 0);
        }
    }

    #[test]
    fn an_empty_or_unreadable_gallery_does_not_resend_old_pixels() {
        let mut g = sample();
        g.decoded = None;
        let mut dst = vec![23; SCREEN_W * SCREEN_H * 4];
        assert!(!g.composite(&[], &mut dst));
        assert_eq!(g.touch(1, 0.5, 0.3, true, true), Touch::Handled);
        assert_eq!(g.touch(1, 0.5, 0.3, false, false), Touch::Handled);
        assert!(!g.fullscreen);
    }

    #[test]
    fn saves_dir_prefers_xdg_data_home_over_home() {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base =
            std::env::temp_dir().join(format!("ifruit-gallery-xdg-{}-{nanos}", std::process::id()));
        let xdg = base.join("xdg");
        let home = base.join("home");
        let xdg_saves = xdg.join("PengVIn/saves");
        let home_saves = home.join(".local/share/PengVIn/saves");
        fs::create_dir_all(&xdg_saves).unwrap();
        fs::create_dir_all(&home_saves).unwrap();

        assert_eq!(saves_dir_from(xdg.to_str(), home.to_str()), Some(xdg_saves));
        assert_eq!(
            saves_dir_from(Some(""), home.to_str()),
            Some(home_saves.clone())
        );
        assert_eq!(saves_dir_from(None, home.to_str()), Some(home_saves));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn validates_photo_names_and_rejects_traversal() {
        assert!(is_valid_photo_name("GA8123456"));
        assert!(is_valid_photo_name("GA411_0001"));
        assert!(is_valid_photo_name("GA8_1"));
        assert!(!is_valid_photo_name("GA8"));
        assert!(!is_valid_photo_name("GA411"));
        assert!(!is_valid_photo_name("../GA81"));
        assert!(!is_valid_photo_name("GA8/1"));
        assert!(!is_valid_photo_name("GA8\\1"));
        assert!(!is_valid_photo_name("GA81.jpg"));
        assert!(!is_valid_photo_name("GA81\0"));
        assert!(!is_valid_photo_name("foo"));
        assert!(!is_valid_photo_name(&format!("GA8{}", "1".repeat(49))));
    }

    #[test]
    fn extracts_jpeg_payload_and_serves_temp_gallery() {
        let mut raw = vec![0x41, 0x53, 0x41, 0x56]; // ASAV prefix
        raw.extend_from_slice(&[0u8; 24]);
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0];
        jpeg.extend_from_slice(&[0x11; 80]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        raw.extend_from_slice(&jpeg);
        raw.extend_from_slice(&[0xaa; 12]);
        assert_eq!(extract_jpeg(&raw), Some(jpeg.as_slice()));
        assert_eq!(extract_jpeg(&[0u8; 100]), None);
        assert_eq!(extract_jpeg(&[0xff, 0xd8, 0xff, 0xe0, 0xff, 0xd9]), None);

        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base =
            std::env::temp_dir().join(format!("ifruit-gallery-api-{}-{nanos}", std::process::id()));
        let s1 = base.join("title1/storage");
        let s2 = base.join("title2/storage");
        fs::create_dir_all(&s1).unwrap();
        fs::create_dir_all(&s2).unwrap();
        fs::write(s1.join("GA411_1"), &raw).unwrap();
        fs::write(s2.join("GA411_1"), &raw).unwrap();
        fs::write(s1.join("GA8123"), &raw).unwrap();
        fs::write(s1.join("ignored.txt"), &raw).unwrap();

        let photos = list_photos_in(&base);
        let list = api_list_from(&photos);
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|p| p.name == "GA411_1"));
        assert!(list.iter().any(|p| p.name == "GA8123"));
        assert_eq!(api_read_jpeg_from(&photos, "GA411_1"), Some(jpeg.clone()));
        assert_eq!(api_read_jpeg_from(&photos, "../GA411_1"), None);
        assert_eq!(api_read_jpeg_from(&photos, "missing"), None);

        let _ = fs::remove_dir_all(&base);
    }
}
