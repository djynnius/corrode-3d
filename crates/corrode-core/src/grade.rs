//! Camera log encodings and show LUTs: how a picture is written for a
//! grading pipeline rather than straight for a display.

use crate::color::{AP1, Chromaticities};

/// How scene light is written into the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    /// Tone mapped and encoded for the display.
    #[default]
    Display,
    /// ACEScct: the ACES grading curve, on the ACEScg primaries.
    AcesCct,
    /// ARRI LogC3 at EI 800, on ARRI Wide Gamut 3.
    LogC3,
    /// ARRI LogC4, on ARRI Wide Gamut 4.
    LogC4,
    /// Sony S-Log3, on S-Gamut3.Cine.
    SLog3,
    /// RED Log3G10, on REDWideGamutRGB.
    Log3G10,
}

const D65: [f64; 2] = [0.3127, 0.3290];

impl Encoding {
    pub const ALL: [Self; 6] = [
        Self::Display,
        Self::AcesCct,
        Self::LogC3,
        Self::LogC4,
        Self::SLog3,
        Self::Log3G10,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::AcesCct => "acescct",
            Self::LogC3 => "logc3",
            Self::LogC4 => "logc4",
            Self::SLog3 => "slog3",
            Self::Log3G10 => "log3g10",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|encoding| encoding.name() == name)
    }

    /// The number shaders know the encoding by.
    pub(crate) fn code(self) -> u32 {
        Self::ALL
            .iter()
            .position(|encoding| *encoding == self)
            .unwrap_or(0) as u32
    }

    /// The primaries the camera records in, for a log encoding.
    pub fn gamut(self) -> Option<Chromaticities> {
        let gamut = |red, green, blue| Chromaticities {
            red,
            green,
            blue,
            white: D65,
        };
        match self {
            Self::Display => None,
            Self::AcesCct => Some(AP1),
            Self::LogC3 => Some(gamut([0.6840, 0.3130], [0.2210, 0.8480], [0.0861, -0.1020])),
            Self::LogC4 => Some(gamut([0.7347, 0.2653], [0.1424, 0.8576], [0.0991, -0.0308])),
            Self::SLog3 => Some(gamut([0.766, 0.275], [0.225, 0.800], [0.089, -0.087])),
            Self::Log3G10 => Some(gamut(
                [0.780308, 0.304253],
                [0.121595, 1.493994],
                [0.095612, -0.084589],
            )),
        }
    }

    /// The code value, from 0 to 1 or a little beyond, for scene light
    /// where 0.18 is a grey card. `Display` has no curve of its own and
    /// is returned unchanged.
    pub fn encode(self, linear: f64) -> f64 {
        let x = linear;
        match self {
            Self::Display => x,
            Self::AcesCct => {
                if x <= 0.0078125 {
                    10.5402377416545 * x + 0.0729055341958355
                } else {
                    (x.log2() + 9.72) / 17.52
                }
            }
            Self::LogC3 => {
                if x > 0.010591 {
                    0.247190 * (5.555556 * x + 0.052272).log10() + 0.385537
                } else {
                    5.367655 * x + 0.092809
                }
            }
            Self::LogC4 => {
                let a = (2f64.powi(18) - 16.0) / 117.45;
                let b = (1023.0 - 95.0) / 1023.0;
                let c = 95.0 / 1023.0;
                let s = (7.0 * std::f64::consts::LN_2 * 2f64.powf(7.0 - 14.0 * c / b)) / (a * b);
                let t = (2f64.powf(14.0 * (-c / b) + 6.0) - 64.0) / a;
                if x >= t {
                    ((a * x + 64.0).log2() - 6.0) / 14.0 * b + c
                } else {
                    (x - t) / s
                }
            }
            Self::SLog3 => {
                if x >= 0.01125 {
                    (420.0 + ((x + 0.01) / 0.19).log10() * 261.5) / 1023.0
                } else {
                    (x * (171.2102946929 - 95.0) / 0.01125 + 95.0) / 1023.0
                }
            }
            Self::Log3G10 => {
                let x = x + 0.01;
                if x < 0.0 {
                    x * 15.1927
                } else {
                    0.224282 * (155.975327 * x + 1.0).log10()
                }
            }
        }
    }
}

/// A 3D lookup table read from a `.cube` file.
#[derive(Clone, Debug, PartialEq)]
pub struct Lut {
    pub title: String,
    /// Entries along each side.
    pub size: u32,
    /// The input values the table's first and last entries stand for.
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    /// `size`³ colours, red changing fastest.
    pub data: Vec<[f32; 3]>,
}

/// The most entries along a side a table may have.
pub const MAX_LUT_SIZE: u32 = 129;

impl Lut {
    /// Read the text of a `.cube` file (the Adobe/Resolve format).
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut title = String::new();
        let mut size = None;
        let (mut domain_min, mut domain_max) = ([0.0; 3], [1.0; 3]);
        let mut data = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let place = number + 1;
            let (word, rest) = line
                .split_once(char::is_whitespace)
                .map_or((line, ""), |(word, rest)| (word, rest.trim()));
            let three = |rest: &str| -> Result<[f32; 3], String> {
                let values: Vec<f32> = rest
                    .split_whitespace()
                    .map(|value| value.parse::<f32>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| format!("line {place}: \"{line}\" is not three numbers"))?;
                match values[..] {
                    [r, g, b] if values.iter().all(|value| value.is_finite()) => Ok([r, g, b]),
                    _ => Err(format!("line {place}: \"{line}\" is not three numbers")),
                }
            };
            match word {
                "TITLE" => title = rest.trim_matches('"').to_owned(),
                "LUT_3D_SIZE" => {
                    let side: u32 = rest
                        .parse()
                        .map_err(|_| format!("line {place}: LUT_3D_SIZE needs a whole number"))?;
                    if !(2..=MAX_LUT_SIZE).contains(&side) {
                        return Err(format!(
                            "line {place}: a table of {side} a side is outside 2 to {MAX_LUT_SIZE}"
                        ));
                    }
                    size = Some(side);
                }
                "LUT_1D_SIZE" => {
                    return Err("this is a 1D table; only 3D tables (LUT_3D_SIZE) are read".into());
                }
                "DOMAIN_MIN" => domain_min = three(rest)?,
                "DOMAIN_MAX" => domain_max = three(rest)?,
                // Older files give the input range this way.
                "LUT_3D_INPUT_RANGE" => {
                    let ends: Vec<f32> = rest
                        .split_whitespace()
                        .filter_map(|value| value.parse().ok())
                        .collect();
                    let [low, high] = ends[..] else {
                        return Err(format!(
                            "line {place}: LUT_3D_INPUT_RANGE needs two numbers"
                        ));
                    };
                    (domain_min, domain_max) = ([low; 3], [high; 3]);
                }
                _ if word.starts_with(|first: char| first.is_ascii_alphabetic()) => {
                    return Err(format!("line {place}: \"{word}\" is not understood"));
                }
                _ => data.push(three(line)?),
            }
        }
        let size = size.ok_or("there is no LUT_3D_SIZE line")?;
        let wanted = (size as usize).pow(3);
        if data.len() != wanted {
            return Err(format!(
                "a table of {size} a side needs {wanted} colours, and the file has {}",
                data.len()
            ));
        }
        if (0..3).any(|channel| domain_max[channel] <= domain_min[channel]) {
            return Err("DOMAIN_MAX must be greater than DOMAIN_MIN".into());
        }
        Ok(Self {
            title,
            size,
            domain_min,
            domain_max,
            data,
        })
    }

    /// The colour the table gives for one put in, blending the eight
    /// entries around it, as the renderer does.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let last = (self.size - 1) as f32;
        let mut low = [0usize; 3];
        let mut part = [0f32; 3];
        for channel in 0..3 {
            let span = self.domain_max[channel] - self.domain_min[channel];
            let at = ((rgb[channel] - self.domain_min[channel]) / span).clamp(0.0, 1.0) * last;
            low[channel] = (at.floor() as usize).min(self.size as usize - 2);
            part[channel] = at - low[channel] as f32;
        }
        let side = self.size as usize;
        let entry = |r: usize, g: usize, b: usize| self.data[r + side * (g + side * b)];
        let mut out = [0.0; 3];
        for corner in 0..8 {
            let step = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
            let weight: f32 = (0..3)
                .map(|channel| {
                    if step[channel] == 1 {
                        part[channel]
                    } else {
                        1.0 - part[channel]
                    }
                })
                .product();
            let colour = entry(low[0] + step[0], low[1] + step[1], low[2] + step[2]);
            for channel in 0..3 {
                out[channel] += colour[channel] * weight;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::{REC709, rgb_from_rgb};
    use glam::DVec3;

    #[test]
    fn a_grey_card_lands_where_each_maker_says() {
        for (encoding, grey) in [
            (Encoding::AcesCct, 0.4135884),
            (Encoding::LogC3, 0.391007),
            (Encoding::LogC4, 0.278396),
            (Encoding::SLog3, 420.0 / 1023.0),
            (Encoding::Log3G10, 1.0 / 3.0),
        ] {
            let value = encoding.encode(0.18);
            assert!((value - grey).abs() < 2e-5, "{encoding:?}: {value}");
        }
        // Black, and the top of each curve's range.
        assert!((Encoding::LogC3.encode(0.0) - 0.092809).abs() < 1e-6);
        assert!((Encoding::LogC4.encode(0.0) - 95.0 / 1023.0).abs() < 1e-4);
        assert!((Encoding::SLog3.encode(0.0) - 95.0 / 1023.0).abs() < 1e-9);
        assert!((Encoding::Log3G10.encode(-0.01)).abs() < 1e-9);
        assert!((Encoding::Log3G10.encode(184.322) - 1.0).abs() < 1e-5);
        assert!((Encoding::AcesCct.encode(0.0) - 0.0729055341958355).abs() < 1e-12);
    }

    #[test]
    fn the_curves_rise_without_a_step_where_their_pieces_join() {
        for encoding in Encoding::ALL {
            assert_eq!(Encoding::from_name(encoding.name()), Some(encoding));
            if encoding == Encoding::Display {
                continue;
            }
            let mut before = encoding.encode(-0.02);
            let mut x: f64 = -0.02;
            while x < 60.0 {
                let next = x + (x.abs() * 0.01).max(1e-4);
                let value = encoding.encode(next);
                assert!(value > before, "{encoding:?} falls at {next}");
                assert!(value - before < 0.01, "{encoding:?} jumps at {next}");
                (x, before) = (next, value);
            }
        }
        assert_eq!(Encoding::from_name("cineon"), None);
    }

    #[test]
    fn camera_gamuts_hold_white_and_take_in_rec709() {
        for encoding in Encoding::ALL {
            let Some(gamut) = encoding.gamut() else {
                continue;
            };
            let matrix = rgb_from_rgb(&gamut, &REC709);
            // Greys stay grey, and every Rec.709 primary is inside.
            assert!((matrix * DVec3::ONE - DVec3::ONE).length() < 1e-9);
            for primary in [DVec3::X, DVec3::Y, DVec3::Z] {
                assert!((matrix * primary).min_element() > -1e-9, "{encoding:?}");
            }
        }
        // Rec.709 red in ARRI Wide Gamut 3, worked out from ARRI's
        // published matrix from XYZ to that gamut.
        let red = rgb_from_rgb(&Encoding::LogC3.gamut().unwrap(), &REC709) * DVec3::X;
        assert!(
            (red - DVec3::new(0.63136, 0.03675, 0.01734)).length() < 2e-4,
            "{red}"
        );
    }

    fn cube(size: u32, colour: impl Fn([f32; 3]) -> [f32; 3]) -> String {
        let mut text = format!("# made for a test\nTITLE \"t\"\nLUT_3D_SIZE {size}\n\n");
        let last = (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    let [r, g, b] = colour([r as f32 / last, g as f32 / last, b as f32 / last]);
                    text += &format!("{r} {g} {b}\n");
                }
            }
        }
        text
    }

    #[test]
    fn reads_a_cube_file_and_looks_colours_up_in_it() {
        let same = Lut::parse(&cube(5, |rgb| rgb)).unwrap();
        assert_eq!((same.size, same.title.as_str()), (5, "t"));
        for colour in [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [0.13, 0.57, 0.91],
            [0.5, 0.25, 0.125],
        ] {
            let out = same.apply(colour);
            for channel in 0..3 {
                assert!((out[channel] - colour[channel]).abs() < 1e-6, "{out:?}");
            }
        }
        // Outside the table's range the nearest edge is used.
        assert_eq!(same.apply([2.0, -1.0, 0.5]), [1.0, 0.0, 0.5]);

        // Red changes fastest: a table that swaps red and blue.
        let swapped = Lut::parse(&cube(3, |[r, g, b]| [b, g, r])).unwrap();
        let out = swapped.apply([0.9, 0.5, 0.1]);
        assert!(
            (out[0] - 0.1).abs() < 1e-6 && (out[2] - 0.9).abs() < 1e-6,
            "{out:?}"
        );

        // A domain other than 0 to 1.
        let text = cube(2, |rgb| rgb).replace(
            "LUT_3D_SIZE 2",
            "LUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2",
        );
        let wide = Lut::parse(&text).unwrap();
        assert!((wide.apply([1.0, 2.0, 0.0])[0] - 0.5).abs() < 1e-6);
        assert!((wide.apply([1.0, 2.0, 0.0])[1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_bad_cube_file_is_refused_with_the_reason() {
        let good = cube(2, |rgb| rgb);
        for (text, expected) in [
            ("0 0 0\n".to_owned(), "there is no LUT_3D_SIZE line"),
            ("LUT_1D_SIZE 16\n".to_owned(), "only 3D tables"),
            ("LUT_3D_SIZE 400\n".to_owned(), "outside 2 to 129"),
            (
                good.replacen("1 1 1\n", "", 1),
                "needs 8 colours, and the file has 7",
            ),
            (
                good.replacen("0 0 0", "0 zero 0", 1),
                "is not three numbers",
            ),
            (good.replacen("0 0 0", "0 0", 1), "is not three numbers"),
            (
                format!("CHANNELS 3\n{good}"),
                "\"CHANNELS\" is not understood",
            ),
            (
                good.replace("LUT_3D_SIZE 2", "LUT_3D_SIZE 2\nDOMAIN_MAX 0 1 1"),
                "DOMAIN_MAX must be greater",
            ),
        ] {
            let problem = Lut::parse(&text).unwrap_err();
            assert!(
                problem.contains(expected),
                "wanted {expected:?} in {problem:?}"
            );
        }
    }
}
