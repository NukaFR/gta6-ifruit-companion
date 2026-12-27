#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn whatup_emoji_matches_the_game_in_latest_and_batched_texts() {
        let h = Handset::default();
        let text = "Café ~BLIP_EMOJI_SILLY~ ~BLIP_EMOJI_SILLY~ 🙂";
        h.update(
            Instant::now(),
            None,
            vec![("A".into(), "first".into()), ("B".into(), text.into())],
            None,
        );
        let mut v = json!({});
        h.write(&mut v);
        assert_eq!(v["game_message"]["body"], "Café 🙃 🙃 🙂");
        assert_eq!(v["game_messages"][1], v["game_message"]);
    }
    #[test]
    fn native_texts_survive_coalescing_and_expire_independently() {
        let h = Handset::default();
        let now = Instant::now();
        h.update(
            now,
            None,
            vec![("A".into(), "one".into()), ("B".into(), "two".into())],
            None,
        );
        let mut v = json!({});
        h.write(&mut v);
        assert_eq!(v["game_messages"][0]["body"], "one");
        assert_eq!(v["game_messages"][1], v["game_message"]);
        assert_ne!(v["game_messages"][0]["id"], v["game_message"]["id"]);
        h.update(
            now + Duration::from_secs(2),
            None,
            vec![("B".into(), "two".into())],
            None,
        );
        let mut w = json!({});
        h.write(&mut w);
        assert_eq!(w["game_messages"].as_array().unwrap().len(), 3);
        assert_ne!(w["game_message"]["id"], v["game_message"]["id"]);
        h.update(now + Duration::from_secs(8), None, vec![], None);
        let mut last = json!({});
        h.write(&mut last);
        assert_eq!(last["game_message"]["body"], "two");
        assert!(last.get("game_messages").is_none());
        h.update(now + Duration::from_secs(10), None, vec![], None);
        let mut cleared = json!({});
        h.write(&mut cleared);
        assert!(cleared.get("game_message").is_none());
    }

    #[test]
    fn ring_edges_bypass_throttling_and_contact_does_not_restart_audio() {
        let h = Handset::default();
        let start = Instant::now();
        h.update(start, None, vec![], None);
        let ringing = start + Duration::from_millis(30);
        assert!(!h.due(ringing, false));
        assert!(h.due(ringing, true));
        let mut call = Call {
            object: 37,
            tone: 2,
            name: "iFruit".into(),
            icon: 0,
        };
        h.update(ringing, Some(call.clone()), vec![], None);
        assert!(h.permits("ring2", ringing));
        let mut early = json!({});
        h.write(&mut early);
        call.icon = 0x123;
        call.name = "Contact".into();
        h.update(ringing + Duration::from_secs(2), Some(call), vec![], None);
        let mut late = json!({});
        h.write(&mut late);
        assert!(early["game_call"]["id"].is_number());
        assert_eq!(early["game_call"]["id"], late["game_call"]["id"]);
        assert_eq!(late["game_call"]["name"], "Contact");
        let ended = ringing + Duration::from_millis(2020);
        assert!(h.due(ended, true));
        h.update(ended, None, vec![], None);
        assert!(!h.permits("ring2", ended));
    }

    #[test]
    fn stale_events_cannot_authorize_assets() {
        let h = Handset::default();
        let now = Instant::now();
        h.update(
            now,
            Some(Call {
                object: 42,
                name: "Test".into(),
                icon: 0x123,
                tone: 1,
            }),
            vec![],
            None,
        );
        assert!(h.permits("ring1", now));
        assert!(h.permits("0000000000000123", now));
        assert!(!h.permits("ring2", now));
        assert!(!h.permits("ring1", now + Duration::from_secs(4)));
        assert!(!h.permits("../audio.rpf", now));
        h.update(now, None, vec![], None);
        assert!(!h.permits("ring1", now));
    }
    #[test]
    fn clockwise_driver_bearings() {
        assert_eq!(directions((0., 0.), (100., 0.), 0.), Some((100., 90.)));
        // Game heading is counterclockwise from north, in radians.
        // A northbound waypoint appears on the right when facing west.
        for (heading, expected) in [
            (std::f32::consts::FRAC_PI_2, 90.0),
            (-std::f32::consts::FRAC_PI_2, -90.0),
            (std::f32::consts::PI, 180.0),
        ] {
            let (distance, bearing) = directions((1., 1.), (1., 11.), heading).unwrap();
            assert_eq!(distance, 10.);
            assert!(
                (bearing - expected).abs() < 0.001,
                "{bearing} != {expected}"
            );
        }
        assert_eq!(directions((0., 0.), (f32::NAN, 1.), 0.), None);
    }
    #[test]
    #[ignore = "requires local installation"]
    fn installed_game_media() {
        for n in 1..=10 {
            assert!(
                load(&format!("ring{n}"))
                    .expect("audio")
                    .starts_with(b"OggS")
            );
        }
        for name in [
            "001a3674d21708b0",
            "0027340e90b8dcfc",
            "007ab3cf7ab4b684",
            "00ff600f5f02fd9c",
        ] {
            assert!(load(name).expect(name).starts_with(b"\x89PNG"));
        }
    }
}

use serde_json::{Value, json};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
const TTL: Duration = Duration::from_secs(3);
#[derive(PartialEq, Clone)]
pub(crate) struct Call {
    pub object: u64,
    pub name: String,
    pub icon: u64,
    pub tone: u8,
}
pub(crate) type Drive = Option<Option<(f32, f32)>>;
#[derive(Default)]
struct State {
    last: Option<Instant>,
    call: Option<Call>,
    drive: Drive,
    id: u32,
    message_id: u32,
    messages: std::collections::VecDeque<(Instant, Value)>,
}
#[derive(Default)]
pub(crate) struct Handset {
    data: Mutex<State>,
    epoch: AtomicU64,
}
impl Handset {
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }
    pub fn due(&self, now: Instant, ring_transition: bool) -> bool {
        ring_transition
            || self
                .data
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .last
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(450))
    }
    pub fn update(
        &self,
        now: Instant,
        call: Option<Call>,
        messages: Vec<(String, String)>,
        drive: Drive,
    ) {
        let mut s = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let active = s.call.is_some()
            || s.drive.is_some()
            || call.is_some()
            || drive.is_some()
            || !messages.is_empty();
        if call.as_ref().map(|c| c.object) != s.call.as_ref().map(|c| c.object)
            || s.last.is_some_and(|t| now.duration_since(t) > TTL)
        {
            s.id = (s.id % 0x7fffffff) + 1;
        }
        s.last = Some(now);
        s.call = call;
        s.drive = drive;
        let expired = s.messages.front().is_some_and(|(t, _)| now >= *t);
        s.messages.retain(|(t, _)| now < *t);
        for (name, body) in messages {
            // WhatUp renders this inline blip as an upside-down smile.
            // Convert after row deduplication so identity stays unchanged.
            let body = body.replace("~BLIP_EMOJI_SILLY~", "🙃");
            s.message_id = (s.message_id % 0x7fffffff) + 1;
            let id = s.message_id;
            if s.messages.len() == 8 {
                s.messages.pop_front();
            }
            s.messages.push_back((
                now + Duration::from_secs(8),
                json!({"id":id,"kind":"sms","name":name,"body":body}),
            ));
        }
        if active || expired {
            self.epoch.fetch_add(1, Ordering::Relaxed);
        }
    }
    pub fn write(&self, v: &mut Value) {
        let now = Instant::now();
        let s = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let Some(left) = s.last.and_then(|t| TTL.checked_sub(now.duration_since(t))) else {
            return;
        };
        if let Some(c) = &s.call {
            v["game_call"] = json!({"id":s.id,"remaining_ms":left.as_millis() as u64,"name":c.name,"icon":format!("{:016x}",c.icon),"tone":c.tone});
        }
        // The watch channel can coalesce snapshots. Preserve recent messages
        // across updates and keep the newest one for single-message clients.
        let mut batch = Vec::new();
        for (t, msg) in &s.messages {
            if *t > now {
                let mut value = msg.clone();
                value["remaining_ms"] = json!(t.duration_since(now).as_millis() as u64);
                batch.push(value);
            }
        }
        if let Some(msg) = batch.last() {
            v["game_message"] = msg.clone();
            if batch.len() > 1 {
                v["game_messages"] = Value::Array(batch);
            }
        }
        if let Some(d) = s.drive {
            v["drive"] = match d {
                Some((distance, bearing)) => {
                    json!({"vehicle":true,"distance":distance,"bearing":bearing})
                }
                None => json!({"vehicle":true}),
            };
        }
    }
    pub fn permits(&self, key: &str, now: Instant) -> bool {
        let s = self.data.lock().unwrap_or_else(|e| e.into_inner());
        s.last.is_some_and(|t| now.duration_since(t) < TTL)
            && s.call.as_ref().is_some_and(|c| {
                (1..=10).contains(&c.tone) && key == format!("ring{}", c.tone)
                    || !matches!(c.icon, 0 | 0x54632661c87478b8)
                        && key == format!("{:016x}", c.icon)
            })
    }
}
pub(crate) fn directions(
    (x, y): (f32, f32),
    (tx, ty): (f32, f32),
    heading_radians: f32,
) -> Option<(f32, f32)> {
    let dx = tx - x;
    let dy = ty - y;
    let d = dx.hypot(dy);
    // atan2f on recent Linux links to GLIBC_2.43. Use the portable double ABI.
    // The title measures heading counterclockwise in radians. Android
    // expects degrees clockwise relative to the direction of travel.
    let relative = f64::from(dx).atan2(f64::from(dy)) + f64::from(heading_radians);
    let a = relative.to_degrees() as f32;
    (d < 100000. && a.is_finite()).then_some((d, a))
}

#[cfg(any(unix, feature = "gallery"))]
#[path = "handset_media.rs"]
mod media;
#[cfg(any(unix, feature = "gallery"))]
pub(super) use media::load;
#[cfg(not(any(unix, feature = "gallery")))]
pub(super) fn load(_: &str) -> Option<Vec<u8>> {
    None
}
