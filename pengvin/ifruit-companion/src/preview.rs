//! Optional artwork beside a native page. The picture never takes ownership
//! of the phone. Only an explicit list provider can offer adjacent rows.
use crate::server::Bridge;
use axum::body::Bytes;
use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

pub const LEN: usize = 720 * 432 * 4;
const LEASE: Duration = Duration::from_millis(400);
const STEP_WINDOW: Duration = Duration::from_millis(150);
const PREFIX: &[u8] = b"IFPV1";

struct Card {
    owner: usize,
    revision: u64,
    route: u32,
    until: Instant,
    pixels: Arc<[u8]>,
    sent: bool,
    directions: u8,
    ticket: u32,
    used: bool,
}

#[derive(Default)]
struct Slot {
    card: Option<Card>,
    conflict: Option<Instant>,
    serial: u32,
}

#[derive(Default)]
pub struct Preview(Mutex<Slot>);

// A card can offer a single step to a neighbouring list row. A mod
// cannot choose keys, request Select or put anything in the input queue.
pub(crate) struct Step {
    pub socket: u64,
    ticket: u32,
    next: bool,
    at: Instant,
}

impl Step {
    pub(crate) fn new(socket: u64, ticket: u32, direction: &str) -> Option<Self> {
        let next = match direction {
            "next" => true,
            "previous" => false,
            _ => return None,
        };
        Some(Self {
            socket,
            ticket,
            next,
            at: Instant::now(),
        })
    }

    pub(crate) fn key(&self) -> u8 {
        if self.next { 0x28 } else { 0x26 }
    }
}

impl Preview {
    pub(crate) fn accepts(&self, route: u32, step: &Step, now: Instant) -> bool {
        let Ok(slot) = self.0.try_lock() else {
            return false;
        };
        let Some(card) = slot.card.as_ref() else {
            return false;
        };
        // A fading preview may still be useful visually. Only a fresh
        // draw and an equally recent press can change the selected row.
        card.sent
            && !card.used
            && card.route == route
            && card.ticket == step.ticket
            && card.directions & (1 << u8::from(step.next)) != 0
            && now.saturating_duration_since(step.at) <= STEP_WINDOW
            && card.until > now + (LEASE - STEP_WINDOW)
    }

    // Only an accepted press spends the ticket. A refused key may be tried
    // again by the user, never automatically on a later tick.
    pub(crate) fn confirm(&self, step: &Step) {
        if let Ok(mut slot) = self.0.lock()
            && let Some(card) = slot.card.as_mut()
            && card.ticket == step.ticket
        {
            card.used = true;
        }
    }
}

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
        self.preview_list(owner, revision, rgba, now, 0);
    }

    pub(crate) fn preview_list(
        &self,
        owner: usize,
        revision: u64,
        rgba: &[u8],
        now: Instant,
        directions: u8,
    ) {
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
            if revision == c.revision && directions == c.directions {
                c.until = now + LEASE;
                return;
            }
        }
        slot.serial = slot.serial.wrapping_add(1).max(1);
        slot.card = Some(Card {
            ticket: slot.serial,
            directions,
            used: false,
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
        let (ticket, directions) = (card.ticket, card.directions);
        drop(slot);
        let packet = compress(&pixels, route, ticket, directions);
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
fn compress(pixels: &[u8], route: u32, ticket: u32, directions: u8) -> Bytes {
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
            && packet.len() + 14 <= u16::MAX as usize
        {
            if directions != 0 {
                // APP15 directly after JPEG SOI. Original viewers skip this
                // private segment and still see the read-only image.
                let mut marker = *b"\xff\xef\x00\x0cIFBR1\0\0\0\0\0";
                marker[9..13].copy_from_slice(&ticket.to_be_bytes());
                marker[13] = directions;
                packet.splice(11..11, marker);
            }
            return Bytes::from(packet);
        }
    }
    Bytes::from_static(PREFIX)
}
