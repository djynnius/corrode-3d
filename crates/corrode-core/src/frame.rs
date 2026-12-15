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
}
