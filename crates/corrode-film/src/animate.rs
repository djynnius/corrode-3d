//! Values that change over a shot: keyframes and the easing between them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How a value travels from one keyframe to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Ease {
    /// At a steady rate.
    #[default]
    Linear,
    /// Hold the value, then jump at the next keyframe.
    Step,
    /// Start and stop gently.
    Smooth,
    /// A cubic bezier curve through (0,0), (x1,y1), (x2,y2) and (1,1), as in
    /// CSS: x is time and y is progress. x1 and x2 must be from 0 to 1.
    Bezier([f64; 4]),
}

impl Ease {
    /// Progress from 0 to 1 at a time from 0 to 1.
    pub fn apply(self, time: f64) -> f64 {
        let time = time.clamp(0.0, 1.0);
        match self {
            Self::Linear => time,
            Self::Step => {
                if time >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Smooth => bezier(0.42, 0.0, 0.58, 1.0, time),
            Self::Bezier([x1, y1, x2, y2]) => {
                bezier(x1.clamp(0.0, 1.0), y1, x2.clamp(0.0, 1.0), y2, time)
            }
        }
    }
}

/// The height of a cubic bezier easing curve at horizontal position `x`.
fn bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let curve = |a: f64, b: f64, t: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    // With x1 and x2 from 0 to 1 the curve never doubles back, so halving
    // the interval finds the one place where it passes `x`.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..50 {
        let middle = (low + high) * 0.5;
        if curve(x1, x2, middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    curve(y1, y2, (low + high) * 0.5)
}

/// A value at one frame of a shot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Key<T> {
    /// Frame of the shot, counting from 0. Fractions are allowed.
    pub frame: f64,
    pub value: T,
    /// How the value travels from this keyframe to the next.
    #[serde(default)]
    pub ease: Ease,
}

/// A value that either stays put or follows keyframes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Animated<T> {
    Fixed(T),
    Keys { keys: Vec<Key<T>> },
}

/// Things that can be mixed part of the way from one value to another.
pub trait Blend: Copy {
    fn blend(self, other: Self, amount: f64) -> Self;
}

impl Blend for f32 {
    fn blend(self, other: Self, amount: f64) -> Self {
        self + (other - self) * amount as f32
    }
}

impl Blend for f64 {
    fn blend(self, other: Self, amount: f64) -> Self {
        self + (other - self) * amount
    }
}

impl<const N: usize> Blend for [f32; N] {
    fn blend(self, other: Self, amount: f64) -> Self {
        std::array::from_fn(|index| self[index].blend(other[index], amount))
    }
}

impl<T: Blend> Animated<T> {
    /// The value at a frame. Before the first keyframe it is the first
    /// value, and after the last it is the last.
    pub fn at(&self, frame: f64) -> T {
        let keys = match self {
            Self::Fixed(value) => return *value,
            Self::Keys { keys } => keys,
        };
        let next = keys.partition_point(|key| key.frame <= frame);
        if next == 0 {
            return keys[0].value;
        }
        let from = &keys[next - 1];
        let Some(to) = keys.get(next) else {
            return from.value;
        };
        let time = (frame - from.frame) / (to.frame - from.frame);
        from.value.blend(to.value, from.ease.apply(time))
    }

    /// Whether the value ever changes.
    pub fn moves(&self) -> bool {
        match self {
            Self::Fixed(_) => false,
            Self::Keys { keys } => keys.len() > 1,
        }
    }

    /// What is wrong with the keyframes, if anything.
    pub fn problem(&self) -> Option<String> {
        let Self::Keys { keys } = self else {
            return None;
        };
        if keys.is_empty() {
            return Some("needs at least one keyframe".into());
        }
        for pair in keys.windows(2) {
            if pair[1].frame.partial_cmp(&pair[0].frame) != Some(std::cmp::Ordering::Greater) {
                return Some(format!(
                    "keyframes must be in order of frame, but frame {} follows frame {}",
                    pair[1].frame, pair[0].frame
                ));
            }
        }
        for key in keys {
            if !key.frame.is_finite() {
                return Some("a keyframe has a frame that is not a number".into());
            }
            if let Ease::Bezier([x1, _, x2, _]) = key.ease
                && !((0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2))
            {
                return Some("bezier x1 and x2 must be from 0 to 1".into());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(ease: Ease) -> Animated<f64> {
        Animated::Keys {
            keys: vec![
                Key {
                    frame: 10.0,
                    value: 2.0,
                    ease,
                },
                Key {
                    frame: 20.0,
                    value: 6.0,
                    ease: Ease::Linear,
                },
            ],
        }
    }

    #[test]
    fn holds_before_the_first_key_and_after_the_last() {
        let value = keys(Ease::Linear);
        assert_eq!(value.at(-5.0), 2.0);
        assert_eq!(value.at(10.0), 2.0);
        assert_eq!(value.at(20.0), 6.0);
        assert_eq!(value.at(99.0), 6.0);
        assert_eq!(Animated::Fixed(3.0).at(7.0), 3.0);
    }

    #[test]
    fn linear_and_step() {
        assert_eq!(keys(Ease::Linear).at(12.5), 3.0);
        assert_eq!(keys(Ease::Step).at(19.9), 2.0);
        assert_eq!(keys(Ease::Step).at(20.0), 6.0);
    }

    #[test]
    fn bezier_matches_known_points() {
        // A bezier with its handles on the diagonal is a straight line.
        let straight = Ease::Bezier([0.25, 0.25, 0.75, 0.75]);
        for time in [0.0, 0.1, 0.5, 0.9, 1.0] {
            assert!((straight.apply(time) - time).abs() < 1e-9);
        }
        // The standard ease-in-out is symmetric and slow at both ends.
        let smooth = Ease::Smooth;
        assert!((smooth.apply(0.5) - 0.5).abs() < 1e-9);
        assert!(smooth.apply(0.1) < 0.05);
        assert!((smooth.apply(0.1) + smooth.apply(0.9) - 1.0).abs() < 1e-9);
        // CSS "ease" (0.25, 0.1, 0.25, 1) is at 0.8024 halfway through.
        let ease = Ease::Bezier([0.25, 0.1, 0.25, 1.0]);
        assert!(
            (ease.apply(0.5) - 0.8024).abs() < 1e-4,
            "{}",
            ease.apply(0.5)
        );
    }

    #[test]
    fn positions_blend_per_axis() {
        let value = Animated::Keys {
            keys: vec![
                Key {
                    frame: 0.0,
                    value: [0.0_f32, 1.0, 2.0],
                    ease: Ease::Linear,
                },
                Key {
                    frame: 4.0,
                    value: [4.0, 1.0, -2.0],
                    ease: Ease::Linear,
                },
            ],
        };
        assert_eq!(value.at(1.0), [1.0, 1.0, 1.0]);
        assert!(value.moves());
    }

    #[test]
    fn finds_keys_out_of_order() {
        let value = Animated::Keys {
            keys: vec![
                Key {
                    frame: 5.0,
                    value: 0.0,
                    ease: Ease::Linear,
                },
                Key {
                    frame: 5.0,
                    value: 1.0,
                    ease: Ease::Linear,
                },
            ],
        };
        assert!(value.problem().unwrap().contains("in order"));
        assert!(Animated::<f64>::Keys { keys: vec![] }.problem().is_some());
        assert_eq!(keys(Ease::Smooth).problem(), None);
    }

    #[test]
    fn reads_from_json() {
        let fixed: Animated<[f32; 3]> = serde_json::from_str("[1, 2, 3]").unwrap();
        assert_eq!(fixed, Animated::Fixed([1.0, 2.0, 3.0]));
        let moving: Animated<f64> = serde_json::from_str(
            r#"{"keys": [{"frame": 0, "value": 1}, {"frame": 24, "value": 2, "ease": {"bezier": [0.2, 0, 0.8, 1]}}]}"#,
        )
        .unwrap();
        assert!(moving.moves());
    }
}
