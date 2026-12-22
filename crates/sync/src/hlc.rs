//! Hybrid logical clock: wall time in milliseconds, a counter for events in the same millisecond
//! and the device id as the final tie-breaker. Timestamps are totally ordered, never go backwards
//! on a device, and stay close to real time, so "last writer" means what the user expects.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{SyncError, SyncResult};

/// A remote timestamp further ahead than this is refused: it would drag every later local edit
/// into the future of a device with a broken clock.
pub const MAX_DRIFT_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hlc {
    pub ms: u64,
    pub counter: u32,
    pub device: String,
}

impl Ord for Hlc {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.ms, self.counter, &self.device).cmp(&(o.ms, o.counter, &o.device))
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// `0001766313600000-000000-<device>`: fixed width, so the text sorts like the timestamp.
impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016}-{:06}-{}", self.ms, self.counter, self.device)
    }
}

impl FromStr for Hlc {
    type Err = SyncError;
    fn from_str(s: &str) -> SyncResult<Self> {
        let bad = || SyncError::Invalid(format!("hlc {s:?}"));
        let mut it = s.splitn(3, '-');
        let ms = it.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
        let counter = it.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
        let device = it
            .next()
            .filter(|d| !d.is_empty())
            .ok_or_else(bad)?
            .to_string();
        Ok(Hlc {
            ms,
            counter,
            device,
        })
    }
}

impl Serialize for Hlc {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Hlc {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// The clock of one device. The caller passes the wall time, which keeps the clock testable.
#[derive(Debug, Clone)]
pub struct Clock {
    device: String,
    last: Option<(u64, u32)>,
}

impl Clock {
    /// `last` is the highest timestamp this device has issued or seen, restored after a restart.
    pub fn new(device: impl Into<String>, last: Option<&Hlc>) -> SyncResult<Self> {
        let device = device.into();
        if device.is_empty() || device.contains(char::is_whitespace) {
            return Err(SyncError::Invalid("device id".into()));
        }
        Ok(Clock {
            device,
            last: last.map(|h| (h.ms, h.counter)),
        })
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    /// The highest timestamp issued or seen, to store and pass to [`Clock::new`] after a restart.
    pub fn last(&self) -> Option<Hlc> {
        self.last.map(|(ms, counter)| Hlc {
            ms,
            counter,
            device: self.device.clone(),
        })
    }

    /// Timestamp for a local change.
    pub fn tick(&mut self, wall_ms: u64) -> Hlc {
        let (ms, counter) = match self.last {
            Some((ms, c)) if ms >= wall_ms => (ms, c + 1),
            _ => (wall_ms, 0),
        };
        self.last = Some((ms, counter));
        Hlc {
            ms,
            counter,
            device: self.device.clone(),
        }
    }

    /// Moves the clock past a timestamp received from another device.
    pub fn observe(&mut self, remote: &Hlc, wall_ms: u64) -> SyncResult<()> {
        if remote.ms > wall_ms + MAX_DRIFT_MS {
            return Err(SyncError::Clock(format!(
                "device {} is {} s ahead",
                remote.device,
                (remote.ms - wall_ms) / 1000
            )));
        }
        let cur = self.last.unwrap_or((0, 0));
        self.last = Some(std::cmp::max(cur, (remote.ms, remote.counter)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_are_strictly_increasing_even_when_the_wall_clock_goes_back() {
        let mut c = Clock::new("a", None).unwrap();
        let t1 = c.tick(1_000);
        let t2 = c.tick(1_000);
        let t3 = c.tick(900);
        let t4 = c.tick(2_000);
        assert!(t1 < t2 && t2 < t3 && t3 < t4);
        assert_eq!((t3.ms, t3.counter), (1_000, 2));
        assert_eq!((t4.ms, t4.counter), (2_000, 0));
    }

    #[test]
    fn observing_a_remote_stamp_moves_the_clock_past_it() {
        let mut c = Clock::new("a", None).unwrap();
        let remote = Hlc {
            ms: 5_000,
            counter: 3,
            device: "b".into(),
        };
        c.observe(&remote, 1_000).unwrap();
        assert!(c.tick(1_000) > remote);
    }

    #[test]
    fn refuses_a_remote_clock_far_in_the_future() {
        let mut c = Clock::new("a", None).unwrap();
        let remote = Hlc {
            ms: 1_000 + MAX_DRIFT_MS + 1,
            counter: 0,
            device: "b".into(),
        };
        assert!(c.observe(&remote, 1_000).is_err());
    }

    #[test]
    fn restores_from_the_last_stamp() {
        let last = Hlc {
            ms: 9_000,
            counter: 7,
            device: "a".into(),
        };
        let mut c = Clock::new("a", Some(&last)).unwrap();
        assert!(c.tick(1_000) > last);
    }

    #[test]
    fn text_form_round_trips_and_sorts_like_the_stamp() {
        let a = Hlc {
            ms: 1_766_313_600_000,
            counter: 2,
            device: "dev-1".into(),
        };
        let b = Hlc {
            ms: 1_766_313_600_000,
            counter: 10,
            device: "dev-0".into(),
        };
        assert_eq!(a.to_string().parse::<Hlc>().unwrap(), a);
        assert!(a < b && a.to_string() < b.to_string());
        assert!("12-x".parse::<Hlc>().is_err());
    }

    #[test]
    fn rejects_bad_device_ids() {
        assert!(Clock::new("", None).is_err());
        assert!(Clock::new("a b", None).is_err());
    }
}
