//! Colour spaces and the conversions between them.
//!
//! The renderer works in ACEScg: scene-linear light with the AP1 primaries
//! and a white point near D60. Colours in scene files are linear Rec.709
//! (the primaries of sRGB), as glTF defines them, and are converted on the
//! way in.

use glam::{DMat3, DVec3};

/// The corners and white point of a colour space, as CIE xy coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chromaticities {
    pub red: [f64; 2],
    pub green: [f64; 2],
    pub blue: [f64; 2],
    pub white: [f64; 2],
}

/// ACES2065-1, the ACES interchange primaries (SMPTE ST 2065-1).
pub const AP0: Chromaticities = Chromaticities {
    red: [0.7347, 0.2653],
    green: [0.0, 1.0],
    blue: [0.0001, -0.077],
    white: [0.32168, 0.33767],
};

/// ACEScg, the ACES working primaries.
pub const AP1: Chromaticities = Chromaticities {
    red: [0.713, 0.293],
    green: [0.165, 0.830],
    blue: [0.128, 0.044],
    white: [0.32168, 0.33767],
};

/// Rec.709, shared by sRGB and HD video, with a D65 white point.
pub const REC709: Chromaticities = Chromaticities {
    red: [0.64, 0.33],
    green: [0.30, 0.60],
    blue: [0.15, 0.06],
    white: [0.3127, 0.3290],
};

/// A display the finished picture is meant for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Display {
    /// A computer monitor: Rec.709 primaries with the sRGB curve.
    #[default]
    Srgb,
    /// An HD video monitor: Rec.709 primaries with a 2.4 gamma (BT.1886).
    Rec709,
}

fn xy_to_xyz(xy: [f64; 2]) -> DVec3 {
    DVec3::new(xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1])
}

/// Matrix taking linear RGB in the given space to CIE XYZ, with white at
/// Y = 1.
pub fn xyz_from_rgb(space: &Chromaticities) -> DMat3 {
    let primaries = DMat3::from_cols(
        xy_to_xyz(space.red),
        xy_to_xyz(space.green),
        xy_to_xyz(space.blue),
    );
    // Scale each primary so that equal amounts of all three make white.
    let scale = primaries.inverse() * xy_to_xyz(space.white);
    DMat3::from_cols(
        primaries.x_axis * scale.x,
        primaries.y_axis * scale.y,
        primaries.z_axis * scale.z,
    )
}

/// Matrix that adapts XYZ colours from one white point to another, using the
/// Bradford method.
pub fn white_adaptation(from_white: [f64; 2], to_white: [f64; 2]) -> DMat3 {
    // Rows of the Bradford cone response matrix.
    let cone = DMat3::from_cols(
        DVec3::new(0.8951, -0.7502, 0.0389),
        DVec3::new(0.2664, 1.7135, -0.0685),
        DVec3::new(-0.1614, 0.0367, 1.0296),
    );
    let from = cone * xy_to_xyz(from_white);
    let to = cone * xy_to_xyz(to_white);
    cone.inverse() * DMat3::from_diagonal(to / from) * cone
}

/// Matrix taking linear RGB from one space to another, adapting the white
/// point if they differ.
pub fn rgb_from_rgb(to: &Chromaticities, from: &Chromaticities) -> DMat3 {
    xyz_from_rgb(to).inverse() * white_adaptation(from.white, to.white) * xyz_from_rgb(from)
}

/// Convert a linear Rec.709 colour, as found in scene files, to ACEScg.
pub fn acescg_from_rec709(rgb: [f32; 3]) -> [f32; 3] {
    let converted = rgb_from_rgb(&AP1, &REC709) * DVec3::from(rgb.map(f64::from));
    converted.to_array().map(|value| value as f32)
}

/// The colour of a glowing black body at a temperature in kelvin, as
/// linear Rec.709 with a luminance of 1, for tinting lights: 3200 for
/// tungsten, 5600 for daylight. Temperatures are held to 1667..25000 K.
///
/// Colours too saturated for Rec.709 (below about 1900 K) are clipped.
pub fn rec709_from_kelvin(kelvin: f64) -> [f32; 3] {
    // Kim et al. (2002), a fit to the Planckian locus in CIE xy.
    let t = kelvin.clamp(1667.0, 25_000.0);
    let x = if t <= 4000.0 {
        -0.2661239e9 / t.powi(3) - 0.2343589e6 / t.powi(2) + 0.8776956e3 / t + 0.179910
    } else {
        -3.0258469e9 / t.powi(3) + 2.1070379e6 / t.powi(2) + 0.2226347e3 / t + 0.240390
    };
    let y = if t <= 2222.0 {
        -1.1063814 * x.powi(3) - 1.34811020 * x.powi(2) + 2.18555832 * x - 0.20219683
    } else if t <= 4000.0 {
        -0.9549476 * x.powi(3) - 1.37418593 * x.powi(2) + 2.09137015 * x - 0.16748867
    } else {
        3.0817580 * x.powi(3) - 5.87338670 * x.powi(2) + 3.75112997 * x - 0.37001483
    };
    let rgb = (xyz_from_rgb(&REC709).inverse() * xy_to_xyz([x, y])).max(DVec3::ZERO);
    let luminance = xyz_from_rgb(&REC709).row(1).dot(rgb);
    (rgb / luminance).to_array().map(|value| value as f32)
}

/// How much each ACEScg channel adds to luminance.
pub fn acescg_luminance_weights() -> DVec3 {
    xyz_from_rgb(&AP1).row(1)
}

/// A matrix that scales saturation about the luminance axis: 1 leaves
/// colours alone, 0 makes them grey.
pub(crate) fn saturation(amount: f64, luminance: DVec3) -> DMat3 {
    DMat3::from_cols(
        DVec3::splat((1.0 - amount) * luminance.x) + DVec3::X * amount,
        DVec3::splat((1.0 - amount) * luminance.y) + DVec3::Y * amount,
        DVec3::splat((1.0 - amount) * luminance.z) + DVec3::Z * amount,
    )
}

/// A 3x3 matrix laid out as shaders expect: three columns, each padded to
/// four values.
pub(crate) fn shader_matrix(matrix: DMat3) -> [[f32; 4]; 3] {
    matrix
        .to_cols_array_2d()
        .map(|column| [column[0] as f32, column[1] as f32, column[2] as f32, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_matrix(actual: DMat3, expected_rows: [[f64; 3]; 3]) {
        for (row, expected) in expected_rows.iter().enumerate() {
            for (column, expected) in expected.iter().enumerate() {
                let value = actual.row(row)[column];
                assert!(
                    (value - expected).abs() < 5e-7,
                    "row {row} column {column}: {value} is not {expected}"
                );
            }
        }
    }

    // Reference values are from the Academy's published matrices.

    #[test]
    fn rec709_to_acescg() {
        assert_matrix(
            rgb_from_rgb(&AP1, &REC709),
            [
                [0.6130974024, 0.3395231462, 0.0473794514],
                [0.0701937225, 0.9163538791, 0.0134523985],
                [0.0206155929, 0.1095697729, 0.8698146342],
            ],
        );
    }

    #[test]
    fn aces2065_to_acescg() {
        assert_matrix(
            rgb_from_rgb(&AP1, &AP0),
            [
                [1.4514393161, -0.2365107469, -0.2149285693],
                [-0.0765537734, 1.1762296998, -0.0996759264],
                [0.0083161484, -0.0060324498, 0.9977163014],
            ],
        );
    }

    #[test]
    fn acescg_luminance() {
        let weights = acescg_luminance_weights();
        assert!((weights - DVec3::new(0.2722287168, 0.6740817658, 0.0536895174)).length() < 1e-9);
    }

    #[test]
    fn white_and_greys_stay_neutral() {
        for level in [0.0, 0.18, 1.0, 7.5] {
            let converted = acescg_from_rec709([level; 3]);
            for channel in converted {
                assert!((channel - level).abs() < 1e-5, "{converted:?}");
            }
        }
    }

    #[test]
    fn round_trip_between_spaces() {
        let there = rgb_from_rgb(&AP1, &REC709);
        let back = rgb_from_rgb(&REC709, &AP1);
        let color = DVec3::new(0.8, 0.1, 0.3);
        assert!((back * (there * color) - color).length() < 1e-12);
    }

    #[test]
    fn saturation_matrix() {
        let luminance = acescg_luminance_weights();
        let color = DVec3::new(0.9, 0.2, 0.1);
        assert!((saturation(1.0, luminance) * color - color).length() < 1e-12);
        let grey = saturation(0.0, luminance) * color;
        assert!((grey - DVec3::splat(luminance.dot(color))).length() < 1e-12);
    }

    #[test]
    fn colour_temperature() {
        let luminance = xyz_from_rgb(&REC709).row(1);
        // Chromaticities of a black body from the CIE 1931 observer.
        for (kelvin, expected) in [
            (2000.0, [0.5267, 0.4133]),
            (3200.0, [0.4234, 0.3990]),
            (5600.0, [0.3302, 0.3391]),
            (6500.0, [0.3135, 0.3236]),
            (10000.0, [0.2806, 0.2883]),
        ] {
            let rgb = DVec3::from(rec709_from_kelvin(kelvin).map(f64::from));
            assert!((luminance.dot(rgb) - 1.0).abs() < 1e-6);
            let xyz = xyz_from_rgb(&REC709) * rgb;
            let sum = xyz.x + xyz.y + xyz.z;
            let (x, y) = (xyz.x / sum, xyz.y / sum);
            assert!(
                (x - expected[0]).abs() < 1e-3 && (y - expected[1]).abs() < 1e-3,
                "{kelvin} K gives ({x:.4}, {y:.4})"
            );
        }
        // Warm light is red-heavy and cool light blue-heavy.
        let [r, _, b] = rec709_from_kelvin(3200.0);
        assert!(r > b * 3.0);
        let [r, _, b] = rec709_from_kelvin(10000.0);
        assert!(b > r);
    }
}
