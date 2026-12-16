//! Go's `time.Time` and `time.Duration`, as greenpack carries them.

/// Seconds from Go's zero time (0001-01-01 00:00:00 UTC) to the Unix epoch.
const GO_ZERO_UNIX: i64 = -62_135_596_800;
const NANOS_PER_SEC: i64 = 1_000_000_000;

/// A Go `time.Time` instant: whole seconds since 1970-01-01 UTC plus
/// nanoseconds. The zone is not carried (greenpack writes UTC).
///
/// `Default` is Go's zero time, 0001-01-01 UTC, **not** the Unix epoch: a
/// missing `time.Time` field decodes to Go's zero time, and Go's zero
/// time is the value greenpack omits when writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GoTime {
    unix_secs: i64,
    nanos: u32,
}

impl GoTime {
    /// Go's zero time, `time.Time{}`.
    pub const ZERO: GoTime = GoTime {
        unix_secs: GO_ZERO_UNIX,
        nanos: 0,
    };

    /// The Unix epoch, 1970-01-01 00:00:00 UTC.
    pub const UNIX_EPOCH: GoTime = GoTime {
        unix_secs: 0,
        nanos: 0,
    };

    /// The instant `unix_secs` seconds plus `nanos` nanoseconds after the
    /// Unix epoch. `None` unless `nanos < 1_000_000_000`.
    pub const fn new(unix_secs: i64, nanos: u32) -> Option<GoTime> {
        if nanos < NANOS_PER_SEC as u32 {
            Some(GoTime { unix_secs, nanos })
        } else {
            None
        }
    }

    /// Go's `time.Unix(sec, nsec)`: nanoseconds outside `[0, 1e9)` are
    /// folded into the seconds. Overflow of the seconds wraps, as in Go.
    pub const fn from_unix_normalized(sec: i64, nsec: i64) -> GoTime {
        let mut sec = sec;
        let mut nsec = nsec;
        if nsec < 0 || nsec >= NANOS_PER_SEC {
            let n = nsec / NANOS_PER_SEC;
            sec = sec.wrapping_add(n);
            nsec -= n * NANOS_PER_SEC;
            if nsec < 0 {
                nsec += NANOS_PER_SEC;
                sec = sec.wrapping_sub(1);
            }
        }
        GoTime {
            unix_secs: sec,
            nanos: nsec as u32,
        }
    }

    /// Seconds since the Unix epoch (Go's `t.Unix()`).
    pub const fn unix_secs(&self) -> i64 {
        self.unix_secs
    }

    /// Nanoseconds within the second, below 1e9 (Go's `t.Nanosecond()`).
    pub const fn nanos(&self) -> u32 {
        self.nanos
    }

    /// Go's `t.IsZero()`.
    pub const fn is_zero(&self) -> bool {
        self.unix_secs == GO_ZERO_UNIX && self.nanos == 0
    }
}

impl Default for GoTime {
    fn default() -> Self {
        GoTime::ZERO
    }
}

#[cfg(feature = "std")]
impl From<std::time::SystemTime> for GoTime {
    fn from(t: std::time::SystemTime) -> GoTime {
        match t.duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => GoTime {
                unix_secs: d.as_secs() as i64,
                nanos: d.subsec_nanos(),
            },
            Err(e) => {
                let d = e.duration();
                GoTime::from_unix_normalized(-(d.as_secs() as i64), -(d.subsec_nanos() as i64))
            }
        }
    }
}

#[cfg(feature = "std")]
impl From<GoTime> for std::time::SystemTime {
    fn from(t: GoTime) -> std::time::SystemTime {
        use std::time::{Duration, UNIX_EPOCH};
        if t.unix_secs >= 0 {
            UNIX_EPOCH + Duration::new(t.unix_secs as u64, t.nanos)
        } else {
            UNIX_EPOCH - Duration::new(t.unix_secs.unsigned_abs(), 0) + Duration::new(0, t.nanos)
        }
    }
}

/// A Go `time.Duration`: signed nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GoDuration(pub i64);

impl TryFrom<GoDuration> for core::time::Duration {
    type Error = GoDuration;
    /// Fails for negative durations, which `core::time::Duration` cannot hold.
    fn try_from(d: GoDuration) -> Result<Self, GoDuration> {
        if d.0 < 0 {
            Err(d)
        } else {
            Ok(core::time::Duration::from_nanos(d.0 as u64))
        }
    }
}

impl TryFrom<core::time::Duration> for GoDuration {
    type Error = core::time::Duration;
    /// Fails above `i64::MAX` nanoseconds (about 292 years).
    fn try_from(d: core::time::Duration) -> Result<Self, core::time::Duration> {
        i64::try_from(d.as_nanos()).map(GoDuration).map_err(|_| d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_matches_go() {
        // Cases from gocompat TestExtLenientRead.
        let t = GoTime::from_unix_normalized(1, 1_000_000_000);
        assert_eq!((t.unix_secs(), t.nanos()), (2, 0));
        let t = GoTime::from_unix_normalized(1, -1);
        assert_eq!((t.unix_secs(), t.nanos()), (0, 999_999_999));
        let t = GoTime::from_unix_normalized(i64::MAX, 2_000_000_000);
        assert_eq!(t.unix_secs(), i64::MIN + 1);
    }

    #[test]
    fn zero_is_not_epoch() {
        assert!(GoTime::default().is_zero());
        assert!(!GoTime::UNIX_EPOCH.is_zero());
        assert!(GoTime::new(0, 1_000_000_000).is_none());
    }
}
