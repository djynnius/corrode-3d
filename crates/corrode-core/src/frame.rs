//! A finished picture held in memory.

use std::fmt;
use std::io::Cursor;

use crate::color::Display;

/// A rendered picture: 8 bits per channel, rows from the top.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and alpha for each pixel, row by row.
    pub rgba: Vec<u8>,
    /// The display the values are encoded for.
    pub display: Display,
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Frame({}x{})", self.width, self.height)
    }
}

/// Why a picture could not be written or read as PNG.
#[derive(Debug)]
pub struct PngError(String);

impl fmt::Display for PngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PngError {}

impl Frame {
    /// The red, green, blue and alpha of one pixel.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let start = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[start],
            self.rgba[start + 1],
            self.rgba[start + 2],
            self.rgba[start + 3],
        ]
    }

    /// Encode as a PNG file.
    pub fn to_png(&self) -> Result<Vec<u8>, PngError> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // Mark sRGB pictures as such so that viewers show the intended
        // colours. PNG has no equally well supported way to mark pictures
        // made for a video monitor, so those are left unmarked.
        if self.display == Display::Srgb {
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        }
        let mut writer = encoder
            .write_header()
            .map_err(|error| PngError(error.to_string()))?;
        writer
            .write_image_data(&self.rgba)
            .map_err(|error| PngError(error.to_string()))?;
        writer
            .finish()
            .map_err(|error| PngError(error.to_string()))?;
        Ok(bytes)
    }

    /// Decode a PNG file. The picture is taken to be sRGB.
    pub fn from_png(bytes: &[u8]) -> Result<Self, PngError> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|error| PngError(error.to_string()))?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| PngError("the picture is too large".into()))?;
        let mut data = vec![0; size];
        let info = reader
            .next_frame(&mut data)
            .map_err(|error| PngError(error.to_string()))?;
        data.truncate(info.buffer_size());
        let rgba = match info.color_type {
            png::ColorType::Rgba => data,
            png::ColorType::Rgb => data
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::Grayscale => data.iter().flat_map(|&v| [v, v, v, 255]).collect(),
            png::ColorType::GrayscaleAlpha => data
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Indexed => {
                return Err(PngError("indexed colour was not expanded".into()));
            }
        };
        Ok(Self {
            width: info.width,
            height: info.height,
            rgba,
            display: Display::Srgb,
        })
    }

    /// Decode a JPEG file. The picture is taken to be sRGB.
    pub fn from_jpeg(bytes: &[u8]) -> Result<Self, PngError> {
        use zune_jpeg::zune_core::bytestream::ZCursor;
        use zune_jpeg::zune_core::colorspace::ColorSpace;
        use zune_jpeg::zune_core::options::DecoderOptions;

        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        let rgba = decoder
            .decode()
            .map_err(|error| PngError(error.to_string()))?;
        let info = decoder
            .info()
            .ok_or_else(|| PngError("the picture has no size".into()))?;
        let (width, height) = (u32::from(info.width), u32::from(info.height));
        if rgba.len() != width as usize * height as usize * 4 {
            return Err(PngError(
                "the picture is not in a colour format this reads".into(),
            ));
        }
        Ok(Self {
            width,
            height,
            rgba,
            display: Display::Srgb,
        })
    }

    /// Decode a PNG or JPEG file, whichever it is.
    pub fn decode(bytes: &[u8]) -> Result<Self, PngError> {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            Self::from_png(bytes)
        } else if bytes.starts_with(&[0xff, 0xd8]) {
            Self::from_jpeg(bytes)
        } else {
            Err(PngError("only PNG and JPEG pictures can be read".into()))
        }
    }

    /// A picture of one colour.
    pub fn filled(width: u32, height: u32, color: [u8; 3]) -> Self {
        let pixel = [color[0], color[1], color[2], 255];
        Self {
            width,
            height,
            rgba: pixel.repeat(width as usize * height as usize),
            display: Display::Srgb,
        }
    }

    /// The part of the picture `width` by `height` whose top left corner
    /// is at `x`, `y`, cut down to what lies inside the picture.
    pub fn cropped(&self, x: u32, y: u32, width: u32, height: u32) -> Self {
        let x = x.min(self.width);
        let y = y.min(self.height);
        let width = width.min(self.width - x);
        let height = height.min(self.height - y);
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for row in y..y + height {
            let start = (row as usize * self.width as usize + x as usize) * 4;
            rgba.extend_from_slice(&self.rgba[start..start + width as usize * 4]);
        }
        Self {
            width,
            height,
            rgba,
            display: self.display,
        }
    }

    /// The picture at another size. Each new pixel is the average of the
    /// part of the old picture it covers, so shrinking does not shimmer;
    /// enlarging blends between neighbours.
    pub fn resized(&self, width: u32, height: u32) -> Self {
        if (width, height) == (self.width, self.height) || self.width == 0 || self.height == 0 {
            return Self {
                width,
                height,
                rgba: if (width, height) == (self.width, self.height) {
                    self.rgba.clone()
                } else {
                    vec![0; width as usize * height as usize * 4]
                },
                display: self.display,
            };
        }
        // One direction at a time: across, then down.
        let across = resample(
            &self.rgba,
            self.width as usize,
            self.height as usize,
            width as usize,
            true,
        );
        let rgba = resample(
            &across,
            width as usize,
            self.height as usize,
            height as usize,
            false,
        );
        Self {
            width,
            height,
            rgba,
            display: self.display,
        }
    }

    /// Copy another picture onto this one with its top left corner at
    /// `x`, `y`.
    pub fn paste(&mut self, other: &Self, x: u32, y: u32) {
        for row in 0..other.height.min(self.height.saturating_sub(y)) {
            let count = other.width.min(self.width.saturating_sub(x)) as usize * 4;
            let from = row as usize * other.width as usize * 4;
            let to = ((y + row) as usize * self.width as usize + x as usize) * 4;
            self.rgba[to..to + count].copy_from_slice(&other.rgba[from..from + count]);
        }
    }
}

/// Resize along one direction. `size` is the picture's width and
/// `lines` its height; `to` is the new width when `across`, otherwise the
/// new height.
fn resample(rgba: &[u8], size: usize, lines: usize, to: usize, across: bool) -> Vec<u8> {
    let from = if across { size } else { lines };
    let (out_width, out_height) = if across { (to, lines) } else { (size, to) };
    let mut out = vec![0_u8; out_width * out_height * 4];
    // For each new pixel, the old pixels it draws on and how much of each.
    let scale = from as f64 / to as f64;
    let mut weights: Vec<(usize, Vec<f32>)> = Vec::with_capacity(to);
    for index in 0..to {
        if scale >= 1.0 {
            // Shrinking: the share of each old pixel that falls inside.
            let start = index as f64 * scale;
            let end = start + scale;
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(from);
            let shares = (first..last)
                .map(|old| ((end.min(old as f64 + 1.0) - start.max(old as f64)) / scale) as f32)
                .collect();
            weights.push((first, shares));
        } else {
            let center = (index as f64 + 0.5) * scale - 0.5;
            let first = center.floor().max(0.0) as usize;
            let second = (first + 1).min(from - 1);
            let blend = (center - first as f64).clamp(0.0, 1.0) as f32;
            if second == first {
                weights.push((first, vec![1.0]));
            } else {
                weights.push((first, vec![1.0 - blend, blend]));
            }
        }
    }
    for line in 0..if across { lines } else { size } {
        for (index, (first, shares)) in weights.iter().enumerate() {
            let mut sum = [0.0_f32; 4];
            for (step, share) in shares.iter().enumerate() {
                let at = if across {
                    (line * size + first + step) * 4
                } else {
                    ((first + step) * size + line) * 4
                };
                for channel in 0..4 {
                    sum[channel] += f32::from(rgba[at + channel]) * share;
                }
            }
            let at = if across {
                (line * out_width + index) * 4
            } else {
                (index * out_width + line) * 4
            };
            for channel in 0..4 {
                out[at + channel] = sum[channel].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip() {
        let frame = Frame {
            width: 3,
            height: 2,
            rgba: (0..24).map(|v| v * 10).collect(),
            display: Display::Srgb,
        };
        let decoded = Frame::from_png(&frame.to_png().unwrap()).unwrap();
        assert_eq!(decoded, frame);
        assert_eq!(decoded.pixel(1, 1), [160, 170, 180, 190]);
    }

    #[test]
    fn resizing_averages_when_shrinking_and_blends_when_enlarging() {
        // Black and white columns, two pixels each.
        let mut frame = Frame::filled(4, 2, [0, 0, 0]);
        for y in 0..2 {
            for x in 2..4 {
                let at = (y * 4 + x) * 4;
                frame.rgba[at..at + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let small = frame.resized(2, 1);
        assert_eq!(small.pixel(0, 0), [0, 0, 0, 255]);
        assert_eq!(small.pixel(1, 0), [255, 255, 255, 255]);
        // Down to one pixel: the average of everything.
        assert_eq!(frame.resized(1, 1).pixel(0, 0), [128, 128, 128, 255]);
        // A size that does not divide evenly keeps the average.
        let third = frame.resized(3, 2);
        let total: u32 = (0..3).map(|x| u32::from(third.pixel(x, 0)[0])).sum();
        assert!((total as i32 - 3 * 128).abs() <= 2, "{total}");

        let large = frame.resized(8, 4);
        assert_eq!((large.width, large.height), (8, 4));
        assert_eq!(large.pixel(0, 0), [0, 0, 0, 255]);
        assert_eq!(large.pixel(7, 3), [255, 255, 255, 255]);
        // Values rise from one side to the other without overshooting.
        let row: Vec<u8> = (0..8).map(|x| large.pixel(x, 1)[0]).collect();
        assert!(row.windows(2).all(|pair| pair[0] <= pair[1]), "{row:?}");
        assert_eq!(frame.resized(4, 2), frame);
    }

    #[test]
    fn cropping_and_pasting() {
        let frame = Frame {
            width: 3,
            height: 2,
            rgba: (0..24).collect(),
            display: Display::Srgb,
        };
        let part = frame.cropped(1, 1, 5, 5);
        assert_eq!((part.width, part.height), (2, 1));
        assert_eq!(part.rgba, [16, 17, 18, 19, 20, 21, 22, 23]);
        let mut canvas = Frame::filled(4, 4, [9, 9, 9]);
        canvas.paste(&frame, 2, 3);
        assert_eq!(canvas.pixel(2, 3), [0, 1, 2, 3]);
        assert_eq!(canvas.pixel(3, 3), [4, 5, 6, 7]);
        assert_eq!(canvas.pixel(1, 3), [9, 9, 9, 255]);
    }

    #[test]
    fn reads_a_jpeg() {
        // A 16 by 16 test card with coloured bars.
        let frame = Frame::decode(include_bytes!("testdata/tiny.jpg")).unwrap();
        assert_eq!((frame.width, frame.height), (16, 16));
        assert_eq!(frame.rgba.len(), 16 * 16 * 4);
        assert!(
            frame
                .rgba
                .iter()
                .skip(3)
                .step_by(4)
                .all(|alpha| *alpha == 255)
        );
        // It is a picture of something, in colour.
        let coloured = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0].abs_diff(p[1]) > 60 || p[1].abs_diff(p[2]) > 60)
            .count();
        assert!(coloured > 40, "{coloured}");
    }

    #[test]
    fn tells_png_from_jpeg_and_refuses_the_rest() {
        let frame = Frame::filled(2, 2, [10, 20, 30]);
        assert_eq!(Frame::decode(&frame.to_png().unwrap()).unwrap(), frame);
        assert!(Frame::decode(b"GIF89a").is_err());
        assert!(Frame::decode(&[0xff, 0xd8, 0xff]).is_err());
    }
}
