//! IES photometric files (LM-63): how strongly a lamp shines in each
//! direction, as its maker measured it.

/// How many steps a profile is kept in, from the axis outwards.
pub const PROFILE_SAMPLES: usize = 64;

/// How a light's strength falls away from its axis, the same all the way
/// round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    /// Strength at even steps of angle from the axis out to `max_angle`,
    /// as a share of the strongest.
    pub samples: [f32; PROFILE_SAMPLES],
    /// Angle from the axis, in radians, beyond which there is no light.
    pub max_angle: f32,
}

impl Profile {
    /// The share of the peak strength at an angle in radians from the
    /// axis.
    pub fn at(&self, angle: f32) -> f32 {
        let last = (PROFILE_SAMPLES - 1) as f32;
        let place = angle.abs() / self.max_angle * last;
        if place.is_nan() || place > last {
            return 0.0;
        }
        if place == last {
            return self.samples[PROFILE_SAMPLES - 1];
        }
        let index = place as usize;
        let part = place - index as f32;
        self.samples[index] * (1.0 - part) + self.samples[index + 1] * part
    }
}

/// What an IES file says.
#[derive(Clone, Debug, PartialEq)]
pub struct Photometry {
    /// Degrees from straight down the lamp's axis, rising.
    pub vertical_deg: Vec<f64>,
    /// Degrees round the axis.
    pub horizontal_deg: Vec<f64>,
    /// Candela for each horizontal angle, at each vertical angle, with the
    /// file's multipliers applied.
    pub candela: Vec<Vec<f64>>,
}

impl Photometry {
    /// Read the text of an IES file.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let tilt = lines
            .by_ref()
            .find_map(|line| line.trim().strip_prefix("TILT=").map(str::trim))
            .ok_or("this is not an IES file: it has no TILT= line")?;
        let rest: String = lines.collect::<Vec<_>>().join(" ");
        let mut numbers = rest
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|word| !word.is_empty())
            .map(|word| {
                word.parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| format!("\"{word}\" is not a number"))
            });
        let mut next = |what: &str| {
            numbers
                .next()
                .unwrap_or_else(|| Err(format!("the file ends before {what}")))
        };
        match tilt {
            "NONE" => {}
            "INCLUDE" => {
                next("the lamp's tilt")?;
                let pairs = next("the lamp's tilt")? as usize;
                for _ in 0..pairs.min(10_000) * 2 {
                    next("the lamp's tilt")?;
                }
            }
            other => {
                return Err(format!(
                    "the lamp's tilt is in another file ({other}), which is not read"
                ));
            }
        }
        next("the number of lamps")?;
        next("the lumens per lamp")?;
        let multiplier = next("the multiplier")?;
        let verticals = next("the number of vertical angles")?;
        let horizontals = next("the number of horizontal angles")?;
        let kind = next("the photometric type")?;
        for what in ["the units", "the width", "the length", "the height"] {
            next(what)?;
        }
        let ballast = next("the ballast factor")?;
        next("the ballast-lamp factor")?;
        next("the input watts")?;
        if kind != 1.0 {
            return Err(
                "only type C photometry is read (the usual kind for lamps and luminaires); this \
                 file is type A or B"
                    .into(),
            );
        }
        let count = |value: f64, what: &str| {
            if (1.0..=10_000.0).contains(&value) && value.fract() == 0.0 {
                Ok(value as usize)
            } else {
                Err(format!("the number of {what} angles cannot be {value}"))
            }
        };
        let (verticals, horizontals) = (
            count(verticals, "vertical")?,
            count(horizontals, "horizontal")?,
        );
        let mut read = |count: usize, what: &str| -> Result<Vec<f64>, String> {
            (0..count).map(|_| next(what)).collect()
        };
        let vertical_deg = read(verticals, "the vertical angles")?;
        let horizontal_deg = read(horizontals, "the horizontal angles")?;
        if vertical_deg.windows(2).any(|pair| pair[1] <= pair[0])
            || vertical_deg[0] < 0.0
            || vertical_deg[verticals - 1] > 180.0
        {
            return Err("the vertical angles must rise from 0 towards 180".into());
        }
        let scale = multiplier * ballast;
        let mut candela = Vec::with_capacity(horizontals);
        for _ in 0..horizontals {
            let row = read(verticals, "the candela values")?;
            if row.iter().any(|value| *value < 0.0) {
                return Err("a candela value is negative".into());
            }
            candela.push(row.into_iter().map(|value| value * scale).collect());
        }
        Ok(Self {
            vertical_deg,
            horizontal_deg,
            candela,
        })
    }

    /// Candela at an angle in degrees from the axis, averaged all the way
    /// round it.
    pub fn around_axis(&self, angle_deg: f64) -> f64 {
        let angles = &self.vertical_deg;
        if angle_deg < angles[0] || angle_deg > angles[angles.len() - 1] {
            return 0.0;
        }
        let above = angles
            .partition_point(|angle| *angle <= angle_deg)
            .min(angles.len() - 1);
        let below = above.saturating_sub(1);
        let part = if above == below {
            0.0
        } else {
            (angle_deg - angles[below]) / (angles[above] - angles[below])
        };
        let at = |row: &Vec<f64>| row[below] * (1.0 - part) + row[above] * part;
        // Each horizontal angle stands for the arc half-way to its
        // neighbours.
        let turns = &self.horizontal_deg;
        if turns.len() < 2 {
            return at(&self.candela[0]);
        }
        let (mut total, mut arc) = (0.0, 0.0);
        for (index, row) in self.candela.iter().enumerate() {
            let before = turns[index] - turns[index.saturating_sub(1)];
            let after = turns[(index + 1).min(turns.len() - 1)] - turns[index];
            let weight = (before + after) * 0.5;
            total += at(row) * weight;
            arc += weight;
        }
        if arc > 0.0 {
            total / arc
        } else {
            at(&self.candela[0])
        }
    }

    /// The lamp's strongest intensity in candela, taken round its axis,
    /// and how it falls away from that.
    pub fn profile(&self) -> Result<(f64, Profile), String> {
        // Where the light stops.
        let angles = &self.vertical_deg;
        let last_lit = (0..angles.len())
            .rev()
            .find(|index| self.candela.iter().any(|row| row[*index] > 0.0))
            .ok_or("the file gives no light in any direction")?;
        let max_deg = angles[(last_lit + 1).min(angles.len() - 1)].max(1.0);
        let mut curve = [0.0_f64; PROFILE_SAMPLES];
        for (index, value) in curve.iter_mut().enumerate() {
            *value = self.around_axis(max_deg * index as f64 / (PROFILE_SAMPLES - 1) as f64);
        }
        let peak = curve.iter().copied().fold(0.0, f64::max);
        if peak <= 0.0 || peak.is_nan() {
            return Err("the file gives no light in any direction".into());
        }
        Ok((
            peak,
            Profile {
                samples: curve.map(|value| (value / peak) as f32),
                max_angle: max_deg.to_radians() as f32,
            },
        ))
    }

    /// Total light output in lumens.
    pub fn lumens(&self) -> f64 {
        // Sum rings of solid angle from the axis outwards.
        let steps = 720;
        let last = self.vertical_deg[self.vertical_deg.len() - 1];
        let width = last / f64::from(steps);
        (0..steps)
            .map(|step| {
                let (from, to) = (f64::from(step) * width, f64::from(step + 1) * width);
                let ring =
                    2.0 * std::f64::consts::PI * (from.to_radians().cos() - to.to_radians().cos());
                self.around_axis((from + to) * 0.5) * ring
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A downlight: 1000 cd on its axis, falling to nothing at 60 degrees,
    /// a little stronger along the room than across it.
    pub const DOWNLIGHT: &str = "IESNA:LM-63-2002
[TEST] none
[MANUFAC] Corrode
TILT=NONE
1 -1 2.0 7 3 1 2 0.1 0.1 0
1.0 1.0 12
0 10 20 30 40 50 60
0 45 90
500 450 400 300 200 100 0
500 450 400 300 200 100 0
500, 450, 400, 300, 200, 100, 0
";

    #[test]
    fn reads_a_file_and_applies_its_multiplier() {
        let lamp = Photometry::parse(DOWNLIGHT).unwrap();
        assert_eq!(lamp.vertical_deg.len(), 7);
        assert_eq!(lamp.horizontal_deg, [0.0, 45.0, 90.0]);
        assert_eq!(lamp.candela[2][0], 1000.0);
        assert_eq!(lamp.around_axis(0.0), 1000.0);
        assert_eq!(lamp.around_axis(25.0), 700.0);
        assert_eq!(lamp.around_axis(60.0), 0.0);
        assert_eq!(lamp.around_axis(75.0), 0.0);

        let (peak, profile) = lamp.profile().unwrap();
        assert_eq!(peak, 1000.0);
        assert!((profile.max_angle - 60_f32.to_radians()).abs() < 1e-6);
        assert_eq!(profile.at(0.0), 1.0);
        assert!((profile.at(30_f32.to_radians()) - 0.6).abs() < 2e-3);
        assert!((profile.at(55_f32.to_radians()) - 0.1).abs() < 2e-3);
        assert_eq!(profile.at(61_f32.to_radians()), 0.0);
        assert_eq!(profile.at(3.0), 0.0);
    }

    #[test]
    fn an_even_lamp_gives_four_pi_lumens_per_candela() {
        let even = "IESNA91\nTILT=INCLUDE\n1\n2\n0 90\n1 1\n1 1000 1 3 1 1 2 0 0 0\n1 1 0\n\
                    0 90 180\n0\n100 100 100\n";
        let lamp = Photometry::parse(even).unwrap();
        let lumens = lamp.lumens();
        assert!(
            (lumens - 400.0 * std::f64::consts::PI).abs() < 0.01,
            "{lumens}"
        );
        let (peak, profile) = lamp.profile().unwrap();
        assert_eq!(peak, 100.0);
        assert_eq!(profile.at(3.1), 1.0);
    }

    #[test]
    fn uneven_lamps_are_averaged_round_their_axis() {
        // Twice as strong along 0 degrees as along 90, measured every 90
        // degrees: the two ends count half as much as the middle.
        let text = "TILT=NONE\n1 1 1 2 3 1 2 0 0 0\n1 1 0\n0 90\n0 90 180\n\
                    200 200\n100 100\n200 200\n";
        let lamp = Photometry::parse(text).unwrap();
        assert_eq!(lamp.around_axis(45.0), 150.0);
    }

    #[test]
    fn says_what_is_wrong_with_a_file() {
        for (text, expected) in [
            ("hello", "it has no TILT= line"),
            ("TILT=lamp.tlt\n1 1 1", "another file (lamp.tlt)"),
            (
                "TILT=NONE\n1 1 1 2 1",
                "the file ends before the photometric type",
            ),
            ("TILT=NONE\n1 1 x", "\"x\" is not a number"),
            (
                "TILT=NONE\n1 1 1 2 1 2 2 0 0 0\n1 1 0\n0 90\n0\n1 1",
                "only type C photometry is read",
            ),
            (
                "TILT=NONE\n1 1 1 2 1 1 2 0 0 0\n1 1 0\n90 0\n0\n1 1",
                "vertical angles must rise",
            ),
            (
                "TILT=NONE\n1 1 1 2 1 1 2 0 0 0\n1 1 0\n0 90\n0\n1",
                "ends before the candela values",
            ),
            (
                "TILT=NONE\n1 1 1 2 1 1 2 0 0 0\n1 1 0\n0 90\n0\n0 0",
                "no light in any direction",
            ),
            (
                "TILT=NONE\n1 1 1 0 1 1 2 0 0 0\n1 1 0",
                "vertical angles cannot be 0",
            ),
        ] {
            let problem = Photometry::parse(text)
                .and_then(|lamp| lamp.profile().map(|_| ()))
                .unwrap_err();
            assert!(
                problem.contains(expected),
                "wanted {expected:?} in {problem:?}"
            );
        }
    }
}
