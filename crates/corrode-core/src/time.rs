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
}
