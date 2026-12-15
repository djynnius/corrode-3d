//! Copying images to the graphics device, with smaller copies for distance.

use crate::scene::Image;

/// A one-pixel texture of a single value.
pub fn solid(device: &wgpu::Device, queue: &wgpu::Queue, rgba: [u8; 4]) -> wgpu::TextureView {
    let image = Image {
        width: 1,
        height: 1,
        rgba: rgba.to_vec(),
    };
    upload(device, queue, &image, false, 1)
}

/// Copy an image to the device along with its chain of half-size copies.
///
/// `is_color` says the image holds sRGB colour rather than plain numbers,
/// which changes both how it is sampled and how it is averaged. Images
/// larger than `max_size` on a side are uploaded at the first size that fits.
pub fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &Image,
    is_color: bool,
    max_size: u32,
) -> wgpu::TextureView {
    let mut levels = vec![Level {
        width: image.width.max(1),
        height: image.height.max(1),
        rgba: image.rgba.clone(),
    }];
    while let Some(next) = levels.last().and_then(|level| level.halved(is_color)) {
        levels.push(next);
    }
    // Drop levels that are too large for the device, keeping at least one.
    let skip = levels
        .iter()
        .take_while(|level| level.width > max_size || level.height > max_size)
        .count()
        .min(levels.len() - 1);
    let levels = &levels[skip..];

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("corrode image"),
        size: wgpu::Extent3d {
            width: levels[0].width,
            height: levels[0].height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if is_color {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (mip_level, level) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: mip_level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &level.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(level.width * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: level.width,
                height: level.height,
                depth_or_array_layers: 1,
            },
        );
    }
    texture.create_view(&Default::default())
}

struct Level {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Level {
    /// The next smaller level, or `None` if this one is a single pixel.
    fn halved(&self, is_color: bool) -> Option<Self> {
        if self.width == 1 && self.height == 1 {
            return None;
        }
        let width = (self.width / 2).max(1);
        let height = (self.height / 2).max(1);
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);

        let texel = |x: u32, y: u32, channel: usize| {
            let x = x.min(self.width - 1) as usize;
            let y = y.min(self.height - 1) as usize;
            self.rgba[(y * self.width as usize + x) * 4 + channel]
        };
        for y in 0..height {
            for x in 0..width {
                for channel in 0..4 {
                    let samples = [
                        texel(x * 2, y * 2, channel),
                        texel(x * 2 + 1, y * 2, channel),
                        texel(x * 2, y * 2 + 1, channel),
                        texel(x * 2 + 1, y * 2 + 1, channel),
                    ];
                    // Colour is averaged as light, not as encoded values, so
                    // that distant textures do not darken. Alpha is never
                    // encoded.
                    let value = if is_color && channel < 3 {
                        let light: f32 = samples.iter().map(|&v| srgb_to_linear(v)).sum();
                        linear_to_srgb(light / 4.0)
                    } else {
                        let sum: u32 = samples.iter().map(|&v| u32::from(v)).sum();
                        ((sum + 2) / 4) as u8
                    };
                    rgba.push(value);
                }
            }
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }
}

fn srgb_to_linear(value: u8) -> f32 {
    let v = f32::from(value) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> u8 {
    let v = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_halve_down_to_one_pixel() {
        let mut level = Level {
            width: 5,
            height: 2,
            rgba: vec![100; 5 * 2 * 4],
        };
        let mut sizes = vec![];
        while let Some(next) = level.halved(false) {
            sizes.push((next.width, next.height));
            level = next;
        }
        assert_eq!(sizes, [(2, 1), (1, 1)]);
        assert_eq!(level.rgba, [100; 4]);
    }

    #[test]
    fn colour_is_averaged_as_light() {
        // Black and white texels side by side.
        let level = Level {
            width: 2,
            height: 1,
            rgba: vec![0, 0, 0, 0, 255, 255, 255, 255],
        };
        let color = level.halved(true).unwrap();
        // Half the light is sRGB 188, not 128. Alpha is a plain average.
        assert_eq!(color.rgba, [188, 188, 188, 128]);
        let data = level.halved(false).unwrap();
        assert_eq!(data.rgba, [128, 128, 128, 128]);
    }

    #[test]
    fn srgb_conversion_round_trips() {
        for value in 0..=255u8 {
            assert_eq!(linear_to_srgb(srgb_to_linear(value)), value);
        }
    }
}
