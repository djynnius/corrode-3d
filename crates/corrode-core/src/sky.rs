//! Light from a photograph of the surroundings: a high dynamic range
//! panorama (an HDRI) wrapped around the scene.

use std::sync::Arc;

use glam::Vec3;

use crate::color;

/// The widest a map is kept. Wider ones are halved until they fit.
pub const MAX_WIDTH: u32 = 2048;
/// The table the reference renderer picks directions from: cells across
/// and down.
pub const PICK_SIZE: (u32, u32) = (128, 64);

/// A panorama of the light all around, laid out with the horizon along
/// its middle row: left to right is once round, top to bottom is from
/// straight up to straight down. The middle of the picture is straight
/// ahead along -Z, with +X to its right.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyMap {
    pub width: u32,
    pub height: u32,
    /// Light arriving from each direction, linear ACEScg, a row at a
    /// time from the top.
    pub pixels: Arc<[[f32; 3]]>,
    /// How far the map is turned about the upright, in radians: positive
    /// brings what was ahead round to the left.
    pub turn: f32,
    /// What every value is multiplied by.
    pub strength: f32,
    /// Whether the camera sees the map behind everything. Otherwise it
    /// sees the scene's background colour.
    pub backdrop: bool,
    /// The map as nine spherical harmonics, before it is turned or
    /// strengthened: enough to light matte surfaces exactly as a smooth
    /// version of the map would.
    smooth: [[f32; 3]; 9],
}

impl SkyMap {
    /// Read a Radiance `.hdr` picture, whose colours are linear Rec.709.
    pub fn from_hdr(bytes: &[u8]) -> Result<Self, String> {
        let (width, height, pixels) = read_hdr(bytes)?;
        Ok(Self::from_rec709(width, height, pixels))
    }

    /// A map from linear Rec.709 values, halved until it is no wider
    /// than [`MAX_WIDTH`].
    pub fn from_rec709(mut width: u32, mut height: u32, mut pixels: Vec<[f32; 3]>) -> Self {
        assert_eq!(pixels.len(), (width * height) as usize);
        while width > MAX_WIDTH && width.is_multiple_of(2) && height.is_multiple_of(2) {
            let (half_width, half_height) = (width / 2, height / 2);
            let mut smaller = Vec::with_capacity((half_width * half_height) as usize);
            for y in 0..half_height {
                for x in 0..half_width {
                    let mut sum = Vec3::ZERO;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        sum += Vec3::from(pixels[((y * 2 + dy) * width + x * 2 + dx) as usize]);
                    }
                    smaller.push((sum * 0.25).to_array());
                }
            }
            (width, height, pixels) = (half_width, half_height, smaller);
        }
        for pixel in &mut pixels {
            // Readers of bad files should not poison the light.
            let clean = pixel.map(|value| {
                if value.is_finite() {
                    value.max(0.0)
                } else {
                    0.0
                }
            });
            *pixel = color::acescg_from_rec709(clean);
        }
        let mut map = Self {
            width,
            height,
            pixels: pixels.into(),
            turn: 0.0,
            strength: 1.0,
            backdrop: true,
            smooth: [[0.0; 3]; 9],
        };
        map.smooth = map.smoothed();
        map
    }

    /// A direction in the world as the map, which may be turned, has it.
    pub fn in_map(&self, direction: Vec3) -> Vec3 {
        let (sine, cosine) = self.turn.sin_cos();
        Vec3::new(
            direction.x * cosine - direction.z * sine,
            direction.y,
            direction.z * cosine + direction.x * sine,
        )
    }

    /// The way a pixel's middle looks, in the world.
    pub fn direction(&self, x: u32, y: u32) -> Vec3 {
        let around =
            ((x as f32 + 0.5) / self.width as f32 - 0.5) * std::f32::consts::TAU - self.turn;
        let down = (y as f32 + 0.5) / self.height as f32 * std::f32::consts::PI;
        Vec3::new(
            around.sin() * down.sin(),
            down.cos(),
            -around.cos() * down.sin(),
        )
    }

    /// Where in the map a direction in the world falls: across and down,
    /// each from 0 to 1.
    pub fn place(&self, direction: Vec3) -> [f32; 2] {
        let around = direction.x.atan2(-direction.z) + self.turn;
        let across = (around / std::f32::consts::TAU + 0.5).rem_euclid(1.0);
        let down = direction.normalize_or_zero().y.clamp(-1.0, 1.0).acos() / std::f32::consts::PI;
        [across, down]
    }

    /// The light arriving from a direction, from the nearest pixel.
    pub fn radiance(&self, direction: Vec3) -> Vec3 {
        let [across, down] = self.place(direction);
        let x = ((across * self.width as f32) as u32).min(self.width - 1);
        let y = ((down * self.height as f32) as u32).min(self.height - 1);
        Vec3::from(self.pixels[(y * self.width + x) as usize]) * self.strength
    }

    /// The share of the whole sphere each pixel of a row covers.
    fn row_share(&self, y: u32) -> f64 {
        let step = std::f64::consts::PI / f64::from(self.height);
        let top = f64::from(y) * step;
        (top.cos() - (top + step).cos()) * 0.5 / f64::from(self.width)
    }

    /// The map as nine spherical harmonics at its strength, for
    /// directions as the map has them (see [`SkyMap::in_map`]).
    pub fn harmonics(&self) -> [[f32; 3]; 9] {
        self.smooth
            .map(|coefficient| coefficient.map(|value| value * self.strength))
    }

    fn smoothed(&self) -> [[f32; 3]; 9] {
        let mut sums = [[0.0f64; 3]; 9];
        for y in 0..self.height {
            // Solid angle of each pixel in this row.
            let weight = self.row_share(y) * 4.0 * std::f64::consts::PI;
            for x in 0..self.width {
                let basis = harmonic_basis(self.direction(x, y));
                let pixel = self.pixels[(y * self.width + x) as usize];
                for (sum, basis) in sums.iter_mut().zip(basis) {
                    for channel in 0..3 {
                        sum[channel] += f64::from(pixel[channel]) * f64::from(basis) * weight;
                    }
                }
            }
        }
        sums.map(|sum| sum.map(|value| value as f32))
    }

    /// The light falling on a matte surface that faces a direction, from
    /// the harmonics: in the units of the map times steradians.
    pub fn irradiance(&self, facing: Vec3) -> Vec3 {
        // How much of each band of harmonics a matte surface gathers.
        let (first, second) = (std::f32::consts::TAU / 3.0, std::f32::consts::FRAC_PI_4);
        let bands = [
            std::f32::consts::PI,
            first,
            first,
            first,
            second,
            second,
            second,
            second,
            second,
        ];
        let basis = harmonic_basis(self.in_map(facing.normalize_or_zero()));
        let mut sum = Vec3::ZERO;
        for ((coefficient, basis), band) in self.harmonics().iter().zip(basis).zip(bands) {
            sum += Vec3::from(*coefficient) * basis * band;
        }
        sum.max(Vec3::ZERO)
    }

    /// A table for picking directions in proportion to how much light
    /// comes from them: for each cell of a [`PICK_SIZE`] grid, a row at a
    /// time, the chance of picking that cell or one before it.
    pub fn pick_table(&self) -> Vec<f32> {
        let (across, down) = PICK_SIZE;
        let weights = color::acescg_luminance_weights();
        // Each cell holds the light of the part of the map it covers,
        // whether that is many pixels or a corner of one: looked up at
        // enough points across it to meet every pixel.
        let points_across = self.width.div_ceil(across).max(1);
        let points_down = self.height.div_ceil(down).max(1);
        let mut cells = vec![0.0f64; (across * down) as usize];
        for cell_y in 0..down {
            for cell_x in 0..across {
                let mut sum = 0.0;
                for point_y in 0..points_down {
                    let v = (f64::from(cell_y)
                        + (f64::from(point_y) + 0.5) / f64::from(points_down))
                        / f64::from(down);
                    let y = ((v * f64::from(self.height)) as u32).min(self.height - 1);
                    // Rows nearer the poles cover less of the sphere.
                    let share = (v * std::f64::consts::PI).sin();
                    for point_x in 0..points_across {
                        let u = (f64::from(cell_x)
                            + (f64::from(point_x) + 0.5) / f64::from(points_across))
                            / f64::from(across);
                        let x = ((u * f64::from(self.width)) as u32).min(self.width - 1);
                        let [r, g, b] = self.pixels[(y * self.width + x) as usize].map(f64::from);
                        sum += (r * weights.x + g * weights.y + b * weights.z) * share;
                    }
                }
                cells[(cell_y * across + cell_x) as usize] = sum;
            }
        }
        // A little everywhere, so that no lit direction is never picked.
        let total: f64 = cells.iter().sum();
        let mut running = 0.0;
        let mut table = Vec::with_capacity(cells.len());
        for (index, cell) in cells.iter().enumerate() {
            let row = index as u32 / across;
            let step = std::f64::consts::PI / f64::from(down);
            let top = f64::from(row) * step;
            let even = (top.cos() - (top + step).cos()) * 0.5 / f64::from(across);
            let chance = if total > 0.0 {
                0.95 * cell / total + 0.05 * even
            } else {
                even
            };
            running += chance;
            table.push(running as f32);
        }
        if let Some(last) = table.last_mut() {
            *last = 1.0;
        }
        table
    }
}

/// The nine real spherical harmonics of the first three bands.
pub fn harmonic_basis(direction: Vec3) -> [f32; 9] {
    let Vec3 { x, y, z } = direction;
    [
        0.282_095,
        0.488_603 * y,
        0.488_603 * z,
        0.488_603 * x,
        1.092_548 * x * y,
        1.092_548 * y * z,
        0.315_392 * (3.0 * z * z - 1.0),
        1.092_548 * x * z,
        0.546_274 * (x * x - y * y),
    ]
}

/// Read a Radiance picture: its size and linear red, green and blue, a
/// row at a time from the top.
fn read_hdr(bytes: &[u8]) -> Result<(u32, u32, Vec<[f32; 3]>), String> {
    if !bytes.starts_with(b"#?") {
        return Err("this is not a Radiance .hdr picture".into());
    }
    let mut at = 0;
    let mut line = || -> Option<&[u8]> {
        let end = at + bytes[at..].iter().position(|byte| *byte == b'\n')?;
        let line = &bytes[at..end];
        at = end + 1;
        Some(line)
    };
    let mut format_seen = false;
    loop {
        let text = line().ok_or("the .hdr file ends before its picture")?;
        if text.is_empty() || text == b"\r" {
            break;
        }
        if let Some(format) = text.strip_prefix(b"FORMAT=") {
            if !format.starts_with(b"32-bit_rle_rgbe") {
                return Err(format!(
                    "the .hdr file is in the format {}; only 32-bit_rle_rgbe is read",
                    String::from_utf8_lossy(format).trim()
                ));
            }
            format_seen = true;
        }
    }
    let _ = format_seen;
    let size = String::from_utf8_lossy(line().ok_or("the .hdr file has no size")?).into_owned();
    let words: Vec<&str> = size.split_whitespace().collect();
    let (width, height) = match words[..] {
        ["-Y", height, "+X", width] => (
            width
                .parse::<u32>()
                .map_err(|_| "the .hdr file's width is not a number")?,
            height
                .parse::<u32>()
                .map_err(|_| "the .hdr file's height is not a number")?,
        ),
        _ => {
            return Err(format!(
                "the .hdr file is laid out as \"{}\"; only \"-Y height +X width\" is read",
                size.trim()
            ));
        }
    };
    if width == 0 || height == 0 || width > 32_768 || height > 16_384 {
        return Err(format!("a .hdr picture of {width}x{height} is not read"));
    }
    let data = &bytes[at..];
    let mut at = 0;
    let short = || "the .hdr file ends before its picture is complete".to_owned();
    let mut pixels = Vec::with_capacity((width * height) as usize);
    let mut row = vec![[0u8; 4]; width as usize];
    for _ in 0..height {
        let packed = (8..32_768).contains(&width)
            && data.get(at..at + 4).is_some_and(|start| {
                start[0] == 2
                    && start[1] == 2
                    && u32::from(start[2]) << 8 | u32::from(start[3]) == width
            });
        if packed {
            at += 4;
            // Each of the four parts of the row is run-length coded on
            // its own.
            for part in 0..4 {
                let mut x = 0;
                while x < width as usize {
                    let count = *data.get(at).ok_or_else(short)?;
                    at += 1;
                    if count > 128 {
                        let run = (count - 128) as usize;
                        let value = *data.get(at).ok_or_else(short)?;
                        at += 1;
                        if x + run > width as usize {
                            return Err("the .hdr file has a run past the end of a row".into());
                        }
                        for pixel in &mut row[x..x + run] {
                            pixel[part] = value;
                        }
                        x += run;
                    } else {
                        let run = count as usize;
                        if run == 0 || x + run > width as usize {
                            return Err("the .hdr file has a run past the end of a row".into());
                        }
                        let values = data.get(at..at + run).ok_or_else(short)?;
                        at += run;
                        for (pixel, value) in row[x..x + run].iter_mut().zip(values) {
                            pixel[part] = *value;
                        }
                        x += run;
                    }
                }
            }
        } else {
            let flat = data.get(at..at + width as usize * 4).ok_or_else(short)?;
            at += width as usize * 4;
            for (pixel, values) in row.iter_mut().zip(flat.as_chunks::<4>().0) {
                *pixel = *values;
            }
        }
        for [r, g, b, e] in &row {
            pixels.push(if *e == 0 {
                [0.0; 3]
            } else {
                // The shared exponent, less the eight bits of each value.
                let scale = 2f32.powi(i32::from(*e) - 136);
                [
                    f32::from(*r) * scale,
                    f32::from(*g) * scale,
                    f32::from(*b) * scale,
                ]
            });
        }
    }
    Ok((width, height, pixels))
}

/// Write linear red, green and blue as a Radiance picture, without
/// run-length coding. For tests and examples.
pub fn write_hdr(width: u32, height: u32, pixels: &[[f32; 3]]) -> Vec<u8> {
    let mut bytes =
        format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {height} +X {width}\n").into_bytes();
    for pixel in pixels {
        let largest = pixel.iter().copied().fold(0.0f32, f32::max);
        if largest < 1e-32 {
            bytes.extend([0; 4]);
            continue;
        }
        // The exponent that brings the largest value just under 256.
        let exponent = largest.log2().floor() as i32 + 1;
        let scale = 2f32.powi(8 - exponent);
        bytes.extend(pixel.map(|value| (value * scale).clamp(0.0, 255.0) as u8));
        bytes.push((exponent + 128) as u8);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn even(value: f32) -> SkyMap {
        SkyMap::from_rec709(64, 32, vec![[value; 3]; 64 * 32])
    }

    #[test]
    fn reads_what_it_writes_flat_or_run_length_coded() {
        let pixels: Vec<[f32; 3]> = (0..16 * 8)
            .map(|index| {
                let step = index as f32;
                [0.25 * step, 3.0, 1000.0 / (step + 1.0)]
            })
            .collect();
        let flat = write_hdr(16, 8, &pixels);
        let (width, height, read) = read_hdr(&flat).unwrap();
        assert_eq!((width, height), (16, 8));
        for (read, wrote) in read.iter().zip(&pixels) {
            let largest = wrote.iter().copied().fold(0.0f32, f32::max);
            for channel in 0..3 {
                // Eight bits against the largest of the three.
                assert!(
                    (read[channel] - wrote[channel]).abs() <= largest / 127.0,
                    "{read:?} {wrote:?}"
                );
            }
        }

        // The same rows, run-length coded: a run of each part, then
        // the rest as they are.
        let header_end = flat.windows(2).rposition(|pair| pair == b"16").unwrap() + 3;
        let mut coded = flat[..header_end].to_vec();
        for row in flat[header_end..].as_chunks::<{ 16 * 4 }>().0 {
            coded.extend([2, 2, 0, 16]);
            for part in 0..4 {
                let values: Vec<u8> = row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|pixel| pixel[part])
                    .collect();
                if values.iter().all(|value| *value == values[0]) {
                    coded.extend([128 + 16, values[0]]);
                } else {
                    coded.push(10);
                    coded.extend(&values[..10]);
                    coded.push(6);
                    coded.extend(&values[10..]);
                }
            }
        }
        assert_eq!(read_hdr(&coded).unwrap().2, read);

        for (bytes, expected) in [
            (&b"P6\n"[..], "not a Radiance"),
            (
                &b"#?RADIANCE\nFORMAT=32-bit_rle_xyze\n\n-Y 1 +X 1\n"[..],
                "only 32-bit_rle_rgbe",
            ),
            (
                &b"#?RADIANCE\n\n+Y 1 +X 1\n"[..],
                "only \"-Y height +X width\"",
            ),
            (
                &flat[..flat.len() - 9],
                "ends before its picture is complete",
            ),
        ] {
            let problem = read_hdr(bytes).unwrap_err();
            assert!(problem.contains(expected), "{problem}");
        }
    }

    #[test]
    fn directions_and_places_agree() {
        let mut map = even(1.0);
        // The middle is ahead, a quarter of the way along is to the left.
        assert!((map.place(Vec3::NEG_Z)[0] - 0.5).abs() < 1e-6);
        assert!((map.place(Vec3::X)[0] - 0.75).abs() < 1e-6);
        assert!(map.place(Vec3::Y)[1] < 1e-6);
        assert!((map.place(Vec3::NEG_Y)[1] - 1.0).abs() < 1e-6);
        for turn in [0.0, 1.0, -2.5] {
            map.turn = turn;
            for (x, y) in [(0, 0), (17, 9), (63, 31), (40, 16)] {
                let [across, down] = map.place(map.direction(x, y));
                assert!(
                    (across * 64.0 - (x as f32 + 0.5)).abs() < 1e-3,
                    "{turn} {x}"
                );
                assert!((down * 32.0 - (y as f32 + 0.5)).abs() < 1e-3, "{turn} {y}");
            }
        }
        // Turned a quarter, what was ahead is now to the left.
        map.turn = std::f32::consts::FRAC_PI_2;
        assert!((map.place(Vec3::NEG_X)[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn an_even_sky_lights_every_surface_alike() {
        let map = even(2.0);
        for facing in [Vec3::Y, Vec3::NEG_Y, Vec3::X, Vec3::new(0.3, -0.5, 0.8)] {
            // Light of 2 from every direction falls as 2 pi on any surface.
            let fallen = map.irradiance(facing);
            assert!(
                (fallen - Vec3::splat(2.0 * std::f32::consts::PI)).length() < 1e-2,
                "{fallen}"
            );
        }
        assert_eq!(map.radiance(Vec3::X), Vec3::splat(2.0));
    }

    #[test]
    fn a_sky_lit_only_from_above_lights_what_faces_up() {
        // The upper half at 1, the lower half dark.
        let pixels: Vec<[f32; 3]> = (0..128 * 64)
            .map(|index| if index / 128 < 32 { [1.0; 3] } else { [0.0; 3] })
            .collect();
        let mut map = SkyMap::from_rec709(128, 64, pixels);
        map.strength = 3.0;
        // Facing up, all of it: 3 pi. Facing sideways, half of that.
        let pi = std::f32::consts::PI;
        assert!(
            (map.irradiance(Vec3::Y).x - 3.0 * pi).abs() < 0.3,
            "{}",
            map.irradiance(Vec3::Y)
        );
        assert!(
            (map.irradiance(Vec3::X).x - 1.5 * pi).abs() < 0.1,
            "{}",
            map.irradiance(Vec3::X)
        );
        assert!(map.irradiance(Vec3::NEG_Y).x < 0.3);

        // Tipped on its side it cannot be, but turned it can: a map lit
        // only ahead lights what faces ahead, and when turned a quarter
        // to the left, what faces left.
        let ahead: Vec<[f32; 3]> = (0..128 * 64)
            .map(|index| {
                if (48..80).contains(&(index % 128)) {
                    [1.0; 3]
                } else {
                    [0.0; 3]
                }
            })
            .collect();
        let mut ahead = SkyMap::from_rec709(128, 64, ahead);
        assert!(ahead.irradiance(Vec3::NEG_Z).x > ahead.irradiance(Vec3::NEG_X).x * 3.0);
        ahead.turn = std::f32::consts::FRAC_PI_2;
        assert!(ahead.irradiance(Vec3::NEG_X).x > ahead.irradiance(Vec3::NEG_Z).x * 3.0);
        assert!(ahead.radiance(Vec3::NEG_X).x > 0.5 && ahead.radiance(Vec3::NEG_Z).x < 0.5);

        // Directions are picked from the lit half almost always.
        let table = map.pick_table();
        assert_eq!(table.len(), 128 * 64);
        let upper = table[128 * 32 - 1];
        assert!(upper > 0.95 && upper < 0.99, "{upper}");
        assert!(table.windows(2).all(|pair| pair[1] >= pair[0]));
        assert_eq!(*table.last().unwrap(), 1.0);
    }

    #[test]
    fn a_wide_map_is_halved_until_it_fits() {
        let map = SkyMap::from_rec709(8192, 4, vec![[0.5; 3]; 8192 * 4]);
        assert_eq!((map.width, map.height), (2048, 1));
        assert!((map.pixels[100][1] - 0.5).abs() < 1e-6);
    }
}
