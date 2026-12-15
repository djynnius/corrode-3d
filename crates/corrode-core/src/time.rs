//! Exact time keeping.
//!
//! Frame rates are stored as a ratio of two integers, and every conversion
//! starts from the integer frame number, so a long timeline never drifts.

use std::fmt;

const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// A frame rate as an exact ratio of frames to seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameRate {
    frames: u32,
    seconds: u32,
}

impl FrameRate {
    pub const FPS_23_976: Self = Self::ratio(24_000, 1_001);
    pub const FPS_24: Self = Self::ratio(24, 1);
    pub const FPS_25: Self = Self::ratio(25, 1);
    pub const FPS_29_97: Self = Self::ratio(30_000, 1_001);
    pub const FPS_30: Self = Self::ratio(30, 1);
    pub const FPS_48: Self = Self::ratio(48, 1);
    pub const FPS_50: Self = Self::ratio(50, 1);
    pub const FPS_59_94: Self = Self::ratio(60_000, 1_001);
    pub const FPS_60: Self = Self::ratio(60, 1);

    const fn ratio(frames: u32, seconds: u32) -> Self {
        Self { frames, seconds }
    }

    /// A rate of `frames` frames every `seconds` seconds.
    ///
    /// Returns `None` if either number is zero.
    pub const fn new(frames: u32, seconds: u32) -> Option<Self> {
        if frames == 0 || seconds == 0 {
            None
        } else {
            Some(Self::ratio(frames, seconds))
        }
    }

    /// Frames in each `seconds()` seconds.
    pub const fn frames(self) -> u32 {
        self.frames
    }

    /// Seconds taken by `frames()` frames.
    pub const fn seconds(self) -> u32 {
        self.seconds
    }

    /// Start time of a frame, in whole nanoseconds, rounded down.
    pub const fn frame_start_nanos(self, frame: u64) -> u128 {
        frame as u128 * self.seconds as u128 * NANOS_PER_SECOND / self.frames as u128
    }

    /// Start time of a frame in seconds.
    pub fn frame_start_seconds(self, frame: u64) -> f64 {
        frame as f64 * f64::from(self.seconds) / f64::from(self.frames)
    }

    /// The frame being shown at a time given in nanoseconds.
    pub const fn frame_at_nanos(self, nanos: u128) -> u64 {
        (nanos * self.frames as u128 / (self.seconds as u128 * NANOS_PER_SECOND)) as u64
    }

    /// Frames per second as a decimal, for display only.
    pub fn as_f64(self) -> f64 {
        f64::from(self.frames) / f64::from(self.seconds)
    }
}

impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.seconds == 1 {
            write!(f, "{}", self.frames)
        } else {
            write!(f, "{}/{}", self.frames, self.seconds)
        }
    }
}

impl std::str::FromStr for FrameRate {
    type Err = String;

    /// Read a frame rate written as a whole number, a fraction such as
    /// `30000/1001`, or one of the usual decimal shorthands for the NTSC
    /// rates (23.976, 29.97, 59.94).
    fn from_str(text: &str) -> Result<Self, String> {
        let error =
            || format!("\"{text}\" is not a frame rate; use one such as 24, 23.976 or 30000/1001");
        let rate = match text.trim() {
            "23.976" | "23.98" => Some(Self::FPS_23_976),
            "29.97" => Some(Self::FPS_29_97),
            "59.94" => Some(Self::FPS_59_94),
            other => match other.split_once('/') {
                Some((frames, seconds)) => Self::new(
                    frames.trim().parse().map_err(|_| error())?,
                    seconds.trim().parse().map_err(|_| error())?,
                ),
                None => match other.parse::<u32>() {
                    Ok(frames) => Self::new(frames, 1),
                    Err(_) => {
                        let value: f64 = other.parse().map_err(|_| error())?;
                        if !(value > 0.0 && value < 100_000.0) {
                            return Err(error());
                        }
                        Self::new((value * 1000.0).round() as u32, 1000)
                    }
                },
            },
        };
        rate.ok_or_else(error)
    }
}

/// A position on a timeline as hours, minutes, seconds and frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timecode {
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
    pub frames: u32,
    /// Whether frame numbers are skipped to keep pace with the clock at
    /// 29.97 and 59.94 frames per second.
    pub drop_frame: bool,
}

impl fmt::Display for Timecode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:02}:{:02}:{:02}{}{:02}",
            self.hours,
            self.minutes,
            self.seconds,
            if self.drop_frame { ';' } else { ':' },
            self.frames
        )
    }
}

impl FrameRate {
    /// Frames counted per second of timecode: the rate rounded to a whole
    /// number, so 24 for 23.976 and 30 for 29.97.
    pub fn timecode_base(self) -> u32 {
        self.as_f64().round().max(1.0) as u32
    }

    /// How many frame numbers drop-frame timecode skips each minute: 2 at
    /// 29.97 and 4 at 59.94. `None` for rates that have no drop-frame form.
    pub fn dropped_per_minute(self) -> Option<u32> {
        if self == Self::FPS_29_97 {
            Some(2)
        } else if self == Self::FPS_59_94 {
            Some(4)
        } else {
            None
        }
    }

    /// The timecode of a frame, counting from 00:00:00:00 at frame 0.
    ///
    /// Drop-frame is used only if asked for and the rate has it.
    pub fn timecode(self, frame: u64, drop_frame: bool) -> Timecode {
        let base = u64::from(self.timecode_base());
        let dropped = self.dropped_per_minute().filter(|_| drop_frame);
        let mut number = frame;
        if let Some(dropped) = dropped {
            let dropped = u64::from(dropped);
            // Numbers are skipped at the start of every minute except each
            // tenth one.
            let per_minute = base * 60 - dropped;
            let per_ten_minutes = base * 600 - dropped * 9;
            let tens = frame / per_ten_minutes;
            let rest = frame % per_ten_minutes;
            number += dropped * 9 * tens;
            if rest >= dropped {
                number += dropped * ((rest - dropped) / per_minute);
            }
        }
        Timecode {
            hours: (number / (base * 3600)) as u32,
            minutes: (number / (base * 60) % 60) as u32,
            seconds: (number / base % 60) as u32,
            frames: (number % base) as u32,
            drop_frame: dropped.is_some(),
        }
    }

    /// The frame that a timecode written as `HH:MM:SS:FF` names, or
    /// `HH:MM:SS;FF` for drop-frame.
    pub fn frame_of_timecode(self, text: &str) -> Result<u64, String> {
        let error = || format!("\"{text}\" is not a timecode; write it as HH:MM:SS:FF");
        let drop_frame = text.contains(';');
        let parts: Vec<u64> = text
            .split([':', ';'])
            .map(|part| part.trim().parse::<u64>().map_err(|_| error()))
            .collect::<Result<_, _>>()?;
        let [hours, minutes, seconds, frames] = parts[..] else {
            return Err(error());
        };
        let base = u64::from(self.timecode_base());
        if minutes > 59 || seconds > 59 || frames >= base {
            return Err(error());
        }
        let mut frame = ((hours * 60 + minutes) * 60 + seconds) * base + frames;
        if drop_frame {
            let dropped = u64::from(self.dropped_per_minute().ok_or_else(|| {
                format!("drop-frame timecode (written with a semicolon) only exists at 29.97 and 59.94 frames per second, not {self}")
            })?);
            let total_minutes = hours * 60 + minutes;
            if seconds == 0 && frames < dropped && !minutes.is_multiple_of(10) {
                return Err(format!(
                    "\"{text}\" is a frame number that drop-frame timecode skips"
                ));
            }
            frame -= dropped * (total_minutes - total_minutes / 10);
        }
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero() {
        assert_eq!(FrameRate::new(0, 1), None);
        assert_eq!(FrameRate::new(24, 0), None);
        assert_eq!(FrameRate::new(24, 1), Some(FrameRate::FPS_24));
    }

    #[test]
    fn no_drift_over_three_hours_at_23_976() {
        let rate = FrameRate::FPS_23_976;
        // Every 24000 frames take exactly 1001 seconds. Eleven such blocks
        // are a little over three hours.
        for block in 0..=11u64 {
            let frame = block * 24_000;
            let nanos = u128::from(block) * 1_001 * NANOS_PER_SECOND;
            assert_eq!(rate.frame_start_nanos(frame), nanos);
            assert_eq!(rate.frame_at_nanos(nanos), frame);
        }
    }

    #[test]
    fn frame_lookup_is_the_inverse_of_frame_start() {
        for rate in [
            FrameRate::FPS_23_976,
            FrameRate::FPS_24,
            FrameRate::FPS_29_97,
            FrameRate::FPS_59_94,
        ] {
            for frame in (0..300_000u64).step_by(997) {
                // Frame starts are rounded down to a nanosecond, so step one
                // nanosecond into the frame before looking it up.
                let inside = rate.frame_start_nanos(frame) + 1;
                assert_eq!(rate.frame_at_nanos(inside), frame, "{rate} frame {frame}");
            }
        }
    }

    #[test]
    fn displays_as_ratio() {
        assert_eq!(FrameRate::FPS_24.to_string(), "24");
        assert_eq!(FrameRate::FPS_23_976.to_string(), "24000/1001");
    }

    #[test]
    fn reads_frame_rates() {
        assert_eq!("24".parse(), Ok(FrameRate::FPS_24));
        assert_eq!("23.976".parse(), Ok(FrameRate::FPS_23_976));
        assert_eq!("30000/1001".parse(), Ok(FrameRate::FPS_29_97));
        assert_eq!(
            "12.5".parse(),
            FrameRate::new(12_500, 1000).ok_or(String::new())
        );
        for bad in ["", "0", "-24", "24/0", "fast"] {
            assert!(bad.parse::<FrameRate>().is_err(), "{bad}");
        }
    }

    #[test]
    fn timecode_without_drop_frame() {
        let rate = FrameRate::FPS_24;
        assert_eq!(rate.timecode(0, false).to_string(), "00:00:00:00");
        assert_eq!(rate.timecode(23, false).to_string(), "00:00:00:23");
        assert_eq!(rate.timecode(24, false).to_string(), "00:00:01:00");
        assert_eq!(
            rate.timecode(86_400 + 24 * 61 + 5, false).to_string(),
            "01:01:01:05"
        );
        // 23.976 counts 24 frames to the timecode second.
        assert_eq!(
            FrameRate::FPS_23_976.timecode(24, false).to_string(),
            "00:00:01:00"
        );
    }

    #[test]
    fn drop_frame_timecode_skips_two_numbers_a_minute() {
        // Known values from SMPTE ST 12-1 for 29.97.
        let rate = FrameRate::FPS_29_97;
        let at = |frame| rate.timecode(frame, true).to_string();
        assert_eq!(at(0), "00:00:00;00");
        assert_eq!(at(1799), "00:00:59;29");
        assert_eq!(at(1800), "00:01:00;02");
        assert_eq!(at(17_981), "00:09:59;29");
        assert_eq!(at(17_982), "00:10:00;00");
        assert_eq!(at(107_892), "01:00:00;00");
        // An hour of timecode is within two frames of an hour of real time.
        let nanos = rate.frame_start_nanos(107_892);
        assert!(nanos.abs_diff(3600 * NANOS_PER_SECOND) < NANOS_PER_SECOND / 10);
        // 59.94 skips four.
        assert_eq!(
            FrameRate::FPS_59_94.timecode(3600, true).to_string(),
            "00:01:00;04"
        );
        // Rates without drop-frame ignore the request.
        assert_eq!(
            FrameRate::FPS_24.timecode(1440, true).to_string(),
            "00:01:00:00"
        );
    }

    #[test]
    fn timecode_and_frame_number_are_inverses() {
        for (rate, drop_frame) in [
            (FrameRate::FPS_24, false),
            (FrameRate::FPS_25, false),
            (FrameRate::FPS_29_97, false),
            (FrameRate::FPS_29_97, true),
            (FrameRate::FPS_59_94, true),
        ] {
            for frame in (0..400_000u64).step_by(331) {
                let text = rate.timecode(frame, drop_frame).to_string();
                assert_eq!(rate.frame_of_timecode(&text), Ok(frame), "{rate} {text}");
            }
        }
    }

    #[test]
    fn refuses_bad_timecode() {
        let rate = FrameRate::FPS_29_97;
        for bad in [
            "",
            "01:00:00",
            "01:60:00:00",
            "01:00:00:30",
            "00:01:00;00",
            "a:b:c:d",
        ] {
            assert!(rate.frame_of_timecode(bad).is_err(), "{bad}");
        }
        assert!(FrameRate::FPS_24.frame_of_timecode("01:00:00;00").is_err());
    }
}
