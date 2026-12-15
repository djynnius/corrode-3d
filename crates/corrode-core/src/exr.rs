//! Writing OpenEXR files: floating-point pictures that keep the full range
//! of scene light, with any number of named channels.
//!
//! Files are scanline images with ZIP compression, which every program that
//! opens EXR can read.

use crate::color::Chromaticities;

/// How many bits each value of a channel is stored with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    /// 16-bit floats: the usual choice for colour. Values are held to
    /// about three significant digits, up to 65504.
    Half,
    /// 32-bit floats: for depth, identifiers and anything that must be
    /// exact.
    Float,
}

/// One channel of a picture, such as `R` or `depth.Z`.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    /// The channel's name. Channels named `layer.X` belong to a layer.
    pub name: String,
    pub precision: Precision,
    /// One value for each pixel, row by row from the top.
    pub samples: Vec<f32>,
}

/// A picture to write: any number of channels of one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub channels: Vec<Channel>,
    /// The colour space of the colour channels.
    pub chromaticities: Option<Chromaticities>,
}

/// Rows compressed together in one block.
const BLOCK_ROWS: usize = 16;

/// The nearest 16-bit float to a value. Values too large for 16 bits
/// become the largest finite one, so files never hold infinities.
pub fn half_from_f32(value: f32) -> u16 {
    const LARGEST: f32 = 65504.0;
    if value.is_nan() {
        return 0x7e00;
    }
    let value = value.clamp(-LARGEST, LARGEST);
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mantissa = bits & 0x007f_ffff;

    if exponent <= 0 {
        // Too small for a normal 16-bit float: store it without the
        // implied leading 1, or as zero.
        if exponent < -10 {
            return sign;
        }
        let whole = mantissa | 0x0080_0000;
        let shift = (14 - exponent) as u32;
        let mut half = (whole >> shift) as u16;
        let remainder = whole & ((1 << shift) - 1);
        let halfway = 1 << (shift - 1);
        if remainder > halfway || (remainder == halfway && half & 1 == 1) {
            half += 1;
        }
        return sign | half;
    }
    let mut half = ((exponent as u16) << 10) | (mantissa >> 13) as u16;
    // Round to the nearest, and to even on a tie. A carry out of the
    // mantissa correctly raises the exponent.
    let remainder = mantissa & 0x1fff;
    if remainder > 0x1000 || (remainder == 0x1000 && half & 1 == 1) {
        half += 1;
    }
    sign | half
}

/// The value of a 16-bit float.
pub fn f32_from_half(half: u16) -> f32 {
    let sign = if half & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((half >> 10) & 0x1f);
    let mantissa = f32::from(half & 0x3ff);
    sign * match exponent {
        0 => mantissa * 2.0_f32.powi(-24),
        31 => {
            if mantissa == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exponent - 15),
    }
}

fn attribute(out: &mut Vec<u8>, name: &str, kind: &str, value: &[u8]) {
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(kind.as_bytes());
    out.push(0);
    out.extend_from_slice(&(value.len() as i32).to_le_bytes());
    out.extend_from_slice(value);
}

/// Rearrange a block's bytes so that they compress well, as the format
/// lays down: the first halves of each pair of bytes, then the second
/// halves, then each byte as its difference from the one before.
fn prepare(raw: &[u8]) -> Vec<u8> {
    let half = raw.len().div_ceil(2);
    let mut out = vec![0; raw.len()];
    for (index, byte) in raw.iter().enumerate() {
        out[if index % 2 == 0 {
            index / 2
        } else {
            half + index / 2
        }] = *byte;
    }
    let mut previous = out.first().copied().unwrap_or(0);
    for byte in out.iter_mut().skip(1) {
        let current = *byte;
        *byte = current.wrapping_sub(previous).wrapping_add(128);
        previous = current;
    }
    out
}

impl Image {
    /// The bytes of an OpenEXR file holding the picture.
    ///
    /// # Panics
    ///
    /// If a channel does not have exactly one value for each pixel.
    pub fn to_bytes(&self) -> Vec<u8> {
        let (width, height) = (self.width as usize, self.height as usize);
        // Channels are stored in order of name.
        let mut channels: Vec<&Channel> = self.channels.iter().collect();
        channels.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        for channel in &channels {
            assert_eq!(
                channel.samples.len(),
                width * height,
                "channel {} is the wrong size",
                channel.name
            );
        }

        let mut out = Vec::new();
        // The format's signature and version 2.
        out.extend_from_slice(&[0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0]);

        let mut list = Vec::new();
        for channel in &channels {
            list.extend_from_slice(channel.name.as_bytes());
            list.push(0);
            let kind: i32 = match channel.precision {
                Precision::Half => 1,
                Precision::Float => 2,
            };
            list.extend_from_slice(&kind.to_le_bytes());
            // Not perceptually linear; three unused bytes; no subsampling.
            list.extend_from_slice(&[0, 0, 0, 0]);
            list.extend_from_slice(&1_i32.to_le_bytes());
            list.extend_from_slice(&1_i32.to_le_bytes());
        }
        list.push(0);
        attribute(&mut out, "channels", "chlist", &list);
        if let Some(space) = &self.chromaticities {
            let mut value = Vec::new();
            for xy in [space.red, space.green, space.blue, space.white] {
                value.extend_from_slice(&(xy[0] as f32).to_le_bytes());
                value.extend_from_slice(&(xy[1] as f32).to_le_bytes());
            }
            attribute(&mut out, "chromaticities", "chromaticities", &value);
        }
        // 3 is ZIP, in blocks of 16 rows.
        attribute(&mut out, "compression", "compression", &[3]);
        let mut window = Vec::new();
        for value in [0, 0, self.width as i32 - 1, self.height as i32 - 1] {
            window.extend_from_slice(&value.to_le_bytes());
        }
        attribute(&mut out, "dataWindow", "box2i", &window);
        attribute(&mut out, "displayWindow", "box2i", &window);
        // Rows are stored from the top down.
        attribute(&mut out, "lineOrder", "lineOrder", &[0]);
        attribute(
            &mut out,
            "pixelAspectRatio",
            "float",
            &1.0_f32.to_le_bytes(),
        );
        attribute(&mut out, "screenWindowCenter", "v2f", &[0; 8]);
        attribute(
            &mut out,
            "screenWindowWidth",
            "float",
            &1.0_f32.to_le_bytes(),
        );
        out.push(0);

        let blocks = height.div_ceil(BLOCK_ROWS);
        let table = out.len();
        out.resize(table + blocks * 8, 0);
        for block in 0..blocks {
            let first_row = block * BLOCK_ROWS;
            let rows = first_row..(first_row + BLOCK_ROWS).min(height);
            let mut raw = Vec::new();
            for row in rows {
                for channel in &channels {
                    let samples = &channel.samples[row * width..(row + 1) * width];
                    match channel.precision {
                        Precision::Half => {
                            for value in samples {
                                raw.extend_from_slice(&half_from_f32(*value).to_le_bytes());
                            }
                        }
                        Precision::Float => {
                            for value in samples {
                                raw.extend_from_slice(&value.to_le_bytes());
                            }
                        }
                    }
                }
            }
            let packed = miniz_oxide::deflate::compress_to_vec_zlib(&prepare(&raw), 6);
            // A block that does not shrink is stored as it is; readers tell
            // by its size.
            let data = if packed.len() < raw.len() {
                &packed
            } else {
                &raw
            };

            let offset = out.len() as u64;
            out[table + block * 8..table + block * 8 + 8].copy_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&(first_row as i32).to_le_bytes());
            out.extend_from_slice(&(data.len() as i32).to_le_bytes());
            out.extend_from_slice(data);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::AP1;

    #[test]
    fn halves_of_known_values() {
        for (value, half) in [
            (0.0_f32, 0x0000_u16),
            (-0.0, 0x8000),
            (1.0, 0x3c00),
            (-2.0, 0xc000),
            (0.5, 0x3800),
            (0.1, 0x2e66),
            (0.18, 0x31c3),
            (65504.0, 0x7bff),
            // The smallest 16-bit float, and half of it, which rounds to
            // even: down to zero.
            (5.960_464_5e-8, 0x0001),
            (2.980_232_2e-8, 0x0000),
            (4.5e-8, 0x0001),
            // The largest value without an implied 1, and the smallest with.
            (6.097_555e-5, 0x03ff),
            (6.103_515_6e-5, 0x0400),
            // Too large: held at the largest finite value, not infinity.
            (1.0e10, 0x7bff),
            (f32::INFINITY, 0x7bff),
            (f32::NEG_INFINITY, 0xfbff),
        ] {
            assert_eq!(half_from_f32(value), half, "{value}");
        }
        assert!(f32_from_half(half_from_f32(f32::NAN)).is_nan());
    }

    #[test]
    fn halves_round_to_nearest_and_back() {
        // Every 16-bit float survives a round trip.
        for half in 0..=0xffff_u16 {
            let value = f32_from_half(half);
            if value.is_finite() {
                assert_eq!(half_from_f32(value), half, "{half:#06x}");
            }
        }
        // 1 + 1/2048 is exactly between two 16-bit floats and goes to the
        // even one, 1; a little more goes up.
        assert_eq!(half_from_f32(1.0 + 1.0 / 2048.0), 0x3c00);
        assert_eq!(half_from_f32(1.0 + 1.1 / 2048.0), 0x3c01);
        assert_eq!(half_from_f32(1.0 + 3.0 / 2048.0), 0x3c02);
        // Rounding up can carry into the next power of two.
        assert_eq!(half_from_f32(1.999_9), 0x4000);
    }

    /// Read back a file written by this module.
    fn read(bytes: &[u8]) -> Vec<(String, Vec<f32>)> {
        assert_eq!(&bytes[..8], &[0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0]);
        let mut at = 8;
        let text = |at: &mut usize| {
            let end = *at + bytes[*at..].iter().position(|byte| *byte == 0).unwrap();
            let text = String::from_utf8(bytes[*at..end].to_vec()).unwrap();
            *at = end + 1;
            text
        };
        let int = |at: usize| i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let mut channels: Vec<(String, i32)> = Vec::new();
        let (mut width, mut height) = (0, 0);
        while bytes[at] != 0 {
            let name = text(&mut at);
            let _kind = text(&mut at);
            let size = int(at) as usize;
            at += 4;
            let value = &bytes[at..at + size];
            if name == "channels" {
                let mut inner = 0;
                while value[inner] != 0 {
                    let end = inner + value[inner..].iter().position(|byte| *byte == 0).unwrap();
                    let name = String::from_utf8(value[inner..end].to_vec()).unwrap();
                    let kind = i32::from_le_bytes(value[end + 1..end + 5].try_into().unwrap());
                    channels.push((name, kind));
                    inner = end + 1 + 16;
                }
            }
            if name == "dataWindow" {
                width = int(at + 8) as usize + 1;
                height = int(at + 12) as usize + 1;
            }
            at += size;
        }
        at += 1;
        let mut out: Vec<(String, Vec<f32>)> = channels
            .iter()
            .map(|(name, _)| (name.clone(), Vec::new()))
            .collect();
        let row_bytes: usize = channels
            .iter()
            .map(|(_, kind)| if *kind == 1 { 2 } else { 4 })
            .sum::<usize>()
            * width;
        for block in 0..height.div_ceil(BLOCK_ROWS) {
            let offset = u64::from_le_bytes(
                bytes[at + block * 8..at + block * 8 + 8]
                    .try_into()
                    .unwrap(),
            ) as usize;
            assert_eq!(int(offset) as usize, block * BLOCK_ROWS);
            let size = int(offset + 4) as usize;
            let data = &bytes[offset + 8..offset + 8 + size];
            let rows = BLOCK_ROWS.min(height - block * BLOCK_ROWS);
            let raw = if size == rows * row_bytes {
                data.to_vec()
            } else {
                let mut packed = miniz_oxide::inflate::decompress_to_vec_zlib(data).unwrap();
                for index in 1..packed.len() {
                    packed[index] = packed[index - 1]
                        .wrapping_add(packed[index])
                        .wrapping_sub(128);
                }
                let half = packed.len().div_ceil(2);
                (0..packed.len())
                    .map(|index| {
                        packed[if index % 2 == 0 {
                            index / 2
                        } else {
                            half + index / 2
                        }]
                    })
                    .collect()
            };
            assert_eq!(raw.len(), rows * row_bytes);
            let mut cursor = 0;
            for _ in 0..rows {
                for (channel, (_, kind)) in channels.iter().enumerate() {
                    for _ in 0..width {
                        if *kind == 1 {
                            let half =
                                u16::from_le_bytes(raw[cursor..cursor + 2].try_into().unwrap());
                            out[channel].1.push(f32_from_half(half));
                            cursor += 2;
                        } else {
                            out[channel].1.push(f32::from_le_bytes(
                                raw[cursor..cursor + 4].try_into().unwrap(),
                            ));
                            cursor += 4;
                        }
                    }
                }
            }
        }
        out
    }

    fn picture(width: u32, height: u32) -> Image {
        let count = (width * height) as usize;
        let ramp = |scale: f32| {
            (0..count)
                .map(|index| index as f32 * scale)
                .collect::<Vec<f32>>()
        };
        Image {
            width,
            height,
            channels: vec![
                Channel {
                    name: "R".into(),
                    precision: Precision::Half,
                    samples: ramp(0.25),
                },
                Channel {
                    name: "G".into(),
                    precision: Precision::Half,
                    samples: ramp(-0.5),
                },
                Channel {
                    name: "B".into(),
                    precision: Precision::Half,
                    samples: vec![0.18; count],
                },
                Channel {
                    name: "depth.Z".into(),
                    precision: Precision::Float,
                    samples: ramp(1.000_123),
                },
            ],
            chromaticities: Some(AP1),
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        // Sizes that end in a short block, and one smaller than a block.
        for (width, height) in [(7, 37), (16, 16), (3, 2), (1, 1)] {
            let image = picture(width, height);
            let channels = read(&image.to_bytes());
            // Channels come back in order of name.
            let names: Vec<&str> = channels.iter().map(|(name, _)| name.as_str()).collect();
            assert_eq!(names, ["B", "G", "R", "depth.Z"]);
            for (name, samples) in &channels {
                let original = image
                    .channels
                    .iter()
                    .find(|channel| &channel.name == name)
                    .unwrap();
                for (read, wrote) in samples.iter().zip(&original.samples) {
                    match original.precision {
                        Precision::Float => assert_eq!(read, wrote),
                        Precision::Half => assert_eq!(*read, f32_from_half(half_from_f32(*wrote))),
                    }
                }
                assert_eq!(samples.len(), (width * height) as usize);
            }
        }
    }

    #[test]
    fn noise_that_does_not_compress_is_stored_as_it_is() {
        let mut state = 12345_u32;
        let samples: Vec<f32> = (0..64 * 16)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                f32::from_bits(state >> 2)
            })
            .collect();
        let image = Image {
            width: 64,
            height: 16,
            channels: vec![Channel {
                name: "Y".into(),
                precision: Precision::Float,
                samples: samples.clone(),
            }],
            chromaticities: None,
        };
        let bytes = image.to_bytes();
        assert_eq!(read(&bytes)[0].1, samples);
    }

    #[test]
    #[should_panic(expected = "wrong size")]
    fn a_channel_of_the_wrong_size_is_refused() {
        let mut image = picture(4, 4);
        image.channels[0].samples.pop();
        image.to_bytes();
    }
}
