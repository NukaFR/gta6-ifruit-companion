#[cfg(test)]
mod tests {
    use super::*;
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
            None,
            None,
        );
        assert!(h.permits("ring1", now));
        assert!(h.permits("0000000000000123", now));
        assert!(!h.permits("ring2", now));
        assert!(!h.permits("ring1", now + Duration::from_secs(4)));
        assert!(!h.permits("../audio.rpf", now));
        h.update(now, None, None, None);
        assert!(!h.permits("ring1", now));
    }
    #[test]
    fn clockwise_driver_bearings() {
        assert_eq!(directions((0., 0.), (100., 0.), 0.), Some((100., 90.)));
        assert_eq!(directions((1., 1.), (1., 11.), 90.), Some((10., 90.)));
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
    message: Option<(Instant, Value)>,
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
    pub fn due(&self, now: Instant) -> bool {
        self.data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last
            .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(450))
    }
    pub fn update(
        &self,
        now: Instant,
        call: Option<Call>,
        message: Option<(u32, String, String)>,
        drive: Drive,
    ) {
        let mut s = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let active = s.call.is_some()
            || s.drive.is_some()
            || call.is_some()
            || drive.is_some()
            || message.is_some();
        if call.as_ref().map(|c| c.object) != s.call.as_ref().map(|c| c.object)
            || s.last.is_some_and(|t| now.duration_since(t) > TTL)
        {
            s.id = (s.id % 0x7fffffff) + 1;
        }
        s.last = Some(now);
        s.call = call;
        s.drive = drive;
        let expired = s.message.as_ref().is_some_and(|(t, _)| now >= *t);
        if expired {
            s.message = None;
        }
        if let Some((uid, name, body)) = message {
            s.message = Some((
                now + Duration::from_secs(8),
                json!({"id":(uid%0x7fffffff)+1,"kind":"sms","name":name,"body":body}),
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
        if let Some((t, msg)) = &s.message
            && *t > now
        {
            v["game_message"] = msg.clone();
            v["game_message"]["remaining_ms"] = json!(t.duration_since(now).as_millis() as u64);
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
    heading: f32,
) -> Option<(f32, f32)> {
    let dx = tx - x;
    let dy = ty - y;
    let d = dx.hypot(dy);
    // atan2f on recent Linux links to GLIBC_2.43. Use the portable double ABI.
    let a = f64::from(dx).atan2(f64::from(dy)).to_degrees() as f32 + heading;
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
