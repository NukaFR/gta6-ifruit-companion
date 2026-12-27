//! Optional read-only artwork beside a native phone page. A preview has
//! no input path, never owns the phone and never changes the stream geometry.
use crate::server::Bridge;
use axum::body::Bytes;
use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

pub const LEN: usize = 720 * 432 * 4;
const LEASE: Duration = Duration::from_millis(400);
const PREFIX: &[u8] = b"IFPV1";

struct Card {
    owner: usize,
    revision: u64,
    route: u32,
    until: Instant,
    pixels: Arc<[u8]>,
    sent: bool,
}

#[derive(Default)]
struct Slot {
    card: Option<Card>,
    conflict: Option<Instant>,
}

#[derive(Default)]
pub struct Preview(Mutex<Slot>);

impl Bridge {
    fn preview_route(&self) -> Option<u32> {
        if !self.accepts_native_touch()
            || self.cell_cam_active.load(Ordering::Acquire)
            || self.stopping.load(Ordering::Acquire)
        {
            return None;
        }
        let pending = self.commands.lock().ok()?;
        let route = pending.route();
        (!pending.call_only && self.picture_current(route) == Some(true)).then_some(route)
    }

    // Called from the owner’s draw callback. Never retain foreign memory.
    // A repeated revision renews the lease without copying the image again.
    pub(crate) fn preview_card(&self, owner: usize, revision: u64, rgba: &[u8], now: Instant) {
        if revision == 0 {
            if let Ok(mut slot) = self.preview.0.lock()
                && slot.card.as_ref().is_some_and(|c| c.owner == owner)
            {
                slot.card = None;
            }
            return;
        }
        if self.preview_tx.receiver_count() == 0 {
            return;
        }
        let Some(route) = self.preview_route() else {
            return;
        };
        let Ok(mut slot) = self.preview.0.lock() else {
            return;
        };
        if rgba.len() != LEN || slot.conflict.is_some_and(|until| now < until) {
            return;
        }
        if let Some(c) = slot.card.as_mut()
            && c.route == route
            && c.until > now
        {
            if owner != c.owner {
                slot.card = None;
                slot.conflict = Some(now + LEASE);
                return;
            }
            if revision == c.revision {
                c.until = now + LEASE;
                return;
            }
        }
        slot.card = Some(Card {
            owner,
            revision,
            route,
            until: now + LEASE,
            pixels: Arc::from(rgba),
            sent: false,
        });
    }

    // Run on the JPEG worker, including on idle ticks and after stow.
    pub(crate) fn encode_preview(&self, now: Instant) {
        if self.preview.0.lock().is_ok_and(|slot| slot.card.is_none())
            && self.preview_tx.borrow().len() == PREFIX.len()
        {
            return;
        }
        let route = (self.preview_tx.receiver_count() > 0)
            .then(|| self.preview_route())
            .flatten();
        let Ok(mut slot) = self.preview.0.lock() else {
            return;
        };
        let Some(card) = slot
            .card
            .as_mut()
            .filter(|c| c.until > now && Some(c.route) == route)
        else {
            slot.card = None;
            self.preview_tx.send_if_modified(|p| {
                if p.len() == PREFIX.len() {
                    return false;
                }
                *p = Bytes::from_static(PREFIX);
                true
            });
            return;
        };
        if card.sent {
            return;
        }
        let pixels = card.pixels.clone();
        let route = card.route;
        drop(slot);
        let packet = compress(&pixels, route);
        if self.preview_route() != Some(route) {
            return;
        }
        let Ok(mut slot) = self.preview.0.lock() else {
            return;
        };
        if let Some(c) = slot.card.as_mut()
            && Arc::ptr_eq(&pixels, &c.pixels)
            && c.until > Instant::now()
        {
            c.sent = true;
            self.preview_tx.send_replace(packet);
        }
    }
}

// Average pairs in both axes. This bounds encoding cost and leaves room
// for a complete card in one short WebSocket frame even at high contrast.
fn compress(pixels: &[u8], route: u32) -> Bytes {
    let mut rgb = Vec::with_capacity(360 * 216 * 3);
    for rows in pixels.as_chunks::<{ 720 * 8 }>().0 {
        let (a, b) = rows.split_at(720 * 4);
        for (p, q) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
            for i in 0..3 {
                let mut total = 0u32;
                for v in [p, q] {
                    total += v[i] as u32 * v[3] as u32 + v[i + 4] as u32 * v[7] as u32;
                }
                rgb.push(((total + 510) / 1020) as u8);
            }
        }
    }
    for quality in [89, 65, 40] {
        let mut packet = Vec::from(PREFIX);
        packet.extend_from_slice(&route.to_be_bytes());
        if JpegEncoder::new_with_quality(&mut packet, quality)
            .encode(&rgb, 360, 216, ExtendedColorType::Rgb8)
            .is_ok()
            && packet.len() <= u16::MAX as usize
        {
            return Bytes::from(packet);
        }
    }
    Bytes::from_static(PREFIX)
}
