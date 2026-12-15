//! Preview materials and their textures.

use std::collections::{BTreeMap, HashMap};

use super::compose::Composer;
use super::layer::{Prim, Property, Value};
use super::mesh::{now, word};
use crate::frame::Frame;
use crate::scene::{AlphaMode, Image, Material, Scene, Texture, Wrap};

/// A material ready for meshes, and the texture coordinates it asks for.
#[derive(Clone, Default)]
pub struct Made {
    pub index: Option<usize>,
    pub uv: Option<String>,
}

#[derive(Default)]
pub struct Materials {
    made: HashMap<(String, bool), Made>,
    pictures: HashMap<String, Option<usize>>,
    /// Pictures put together from single channels of others.
    joined: HashMap<[Channel; 4], usize>,
    textures: HashMap<Texture, usize>,
}

/// Where one channel of a picture comes from: another picture, or one
/// level throughout.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Channel {
    Level(u8),
    Of(usize, usize),
}

/// What feeds an input of a shader.
enum Input<'s> {
    Value(&'s Value),
    Texture { shader: &'s Prim, output: String },
}

/// The prim and property at the far end of a chain of connections.
fn follow<'s>(
    root: &'s Prim,
    property: &'s Property,
) -> Option<(&'s Prim, String, Option<&'s Property>)> {
    let mut target = property.targets.items().into_iter().next()?;
    for _ in 0..64 {
        let (path, name) = target.rsplit_once('.')?;
        let prim = root.at(path)?;
        let next = prim.properties.get(name);
        let further = next.and_then(|next| next.targets.items().into_iter().next());
        match further {
            Some(further) => target = further,
            None => return Some((prim, name.to_owned(), next)),
        }
    }
    None
}

fn input<'s>(root: &'s Prim, shader: &'s Prim, name: &str) -> Option<Input<'s>> {
    let property = shader.properties.get(&format!("inputs:{name}"))?;
    if let Some((prim, output, end)) = follow(root, property) {
        if prim.kind == "Shader" && output.starts_with("outputs:") {
            return Some(Input::Texture {
                shader: prim,
                output: output["outputs:".len()..].to_owned(),
            });
        }
        // An input of the material itself.
        if let Some(value) = end.and_then(now) {
            return Some(Input::Value(value));
        }
    }
    now(property).map(Input::Value)
}

impl Materials {
    /// The material at a path, for a surface seen from one side or both.
    pub fn at(
        &mut self,
        root: &Prim,
        path: &str,
        double_sided: bool,
        scene: &mut Scene,
        composer: &mut Composer,
    ) -> Made {
        let key = (path.to_owned(), double_sided);
        if let Some(made) = self.made.get(&key) {
            return made.clone();
        }
        let made = match root.at(path) {
            Some(prim) => self.make(root, prim, path, double_sided, scene, composer),
            None => {
                composer
                    .warnings
                    .insert(format!("the material {path} is missing"));
                Made::default()
            }
        };
        self.made.insert(key, made.clone());
        made
    }

    fn make(
        &mut self,
        root: &Prim,
        prim: &Prim,
        path: &str,
        double_sided: bool,
        scene: &mut Scene,
        composer: &mut Composer,
    ) -> Made {
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut material = Material {
            name: Some(name.to_owned()),
            double_sided,
            ..Material::default()
        };
        let surface = ["outputs:surface", "outputs:glslfx:surface"]
            .iter()
            .find_map(|output| follow(root, prim.properties.get(*output)?));
        let shader = surface.map(|(shader, _, _)| shader);
        let Some(shader) = shader.filter(|s| word(s, "info:id") == Some("UsdPreviewSurface"))
        else {
            composer.warnings.insert(format!(
                "the material {name} has no preview surface and is shown plain grey"
            ));
            return Made {
                index: Some(scene.add_material(material)),
                uv: None,
            };
        };

        let mut uv = None;
        let mut channel_of =
            |this: &mut Self, name: &str, composer: &mut Composer, scene: &mut Scene| {
                let Some(Input::Texture { shader, output }) = input(root, shader, name) else {
                    return None;
                };
                let (image, texture) = this.picture(root, shader, scene, composer, &mut uv)?;
                let channel = match output.as_str() {
                    "g" => 1,
                    "b" => 2,
                    "a" => 3,
                    _ => 0,
                };
                // The picture's values are stretched by this much.
                let scale = match input(root, shader, "scale") {
                    Some(Input::Value(value)) => value.vector::<4>().unwrap_or([1.0; 4]),
                    _ => [1.0; 4],
                };
                let shifted = match input(root, shader, "bias") {
                    Some(Input::Value(value)) => value
                        .numbers()
                        .is_some_and(|bias| bias.iter().any(|&b| b != 0.0)),
                    _ => false,
                };
                if shifted && name != "normal" {
                    composer
                        .warnings
                        .insert("a texture's \"bias\" is not supported and was ignored".into());
                }
                Some((image, channel, texture, scale))
            };
        let level = |name: &str, default: f64| match input(root, shader, name) {
            Some(Input::Value(value)) => value.number().unwrap_or(default),
            _ => default,
        };
        let color = |name: &str, default: f64| match input(root, shader, name) {
            Some(Input::Value(value)) => value.vector::<3>().unwrap_or([default; 3]),
            _ => [default; 3],
        };

        for (name, default) in [
            ("useSpecularWorkflow", 0.0),
            ("clearcoat", 0.0),
            ("displacement", 0.0),
        ] {
            let is_fed = matches!(input(root, shader, name), Some(Input::Texture { .. }));
            if is_fed || level(name, default) != default {
                composer.warnings.insert(format!(
                    "\"{name}\" of a material is not supported and was ignored"
                ));
            }
        }

        let diffuse = channel_of(self, "diffuseColor", composer, scene);
        let opacity = channel_of(self, "opacity", composer, scene);
        let metallic = channel_of(self, "metallic", composer, scene);
        let roughness = channel_of(self, "roughness", composer, scene);
        let occlusion = channel_of(self, "occlusion", composer, scene);
        let emissive = channel_of(self, "emissiveColor", composer, scene);
        let normal = channel_of(self, "normal", composer, scene);

        let mut base = color("diffuseColor", 0.18);
        if let Some((_, _, _, scale)) = diffuse {
            base = [scale[0], scale[1], scale[2]];
        }
        let alpha = opacity.map_or_else(
            || level("opacity", 1.0),
            |(_, channel, _, scale)| scale[channel],
        );
        let [r, g, b] = base.map(|value| value as f32);
        material.base_color = [r, g, b, alpha as f32];
        if let Some((_, _, texture, _)) = diffuse.or(opacity) {
            let mut channels = [Channel::Level(255); 4];
            if let Some((image, _, _, _)) = diffuse {
                for (index, channel) in channels.iter_mut().take(3).enumerate() {
                    *channel = Channel::Of(image, index);
                }
            }
            if let Some((image, channel, _, _)) = opacity {
                channels[3] = Channel::Of(image, channel);
            }
            material.base_color_texture = Some(self.joined(channels, texture, scene));
        }

        let threshold = level("opacityThreshold", 0.0);
        material.alpha_mode = if threshold > 0.0 {
            AlphaMode::Mask {
                cutoff: threshold as f32,
            }
        } else if opacity.is_some() || alpha < 1.0 {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        };

        material.metallic = metallic.map_or_else(
            || level("metallic", 0.0),
            |(_, channel, _, scale)| scale[channel],
        ) as f32;
        material.roughness = roughness.map_or_else(
            || level("roughness", 0.5),
            |(_, channel, _, scale)| scale[channel],
        ) as f32;
        if let Some((_, _, texture, _)) = roughness.or(metallic) {
            let of = |source: Option<(usize, usize, Texture, [f64; 4])>| {
                source.map_or(Channel::Level(255), |(image, channel, _, _)| {
                    Channel::Of(image, channel)
                })
            };
            let channels = [
                Channel::Level(255),
                of(roughness),
                of(metallic),
                Channel::Level(255),
            ];
            material.metallic_roughness_texture = Some(self.joined(channels, texture, scene));
        }
        if let Some((image, channel, texture, _)) = occlusion {
            let channels = [
                Channel::Of(image, channel),
                Channel::Level(255),
                Channel::Level(255),
                Channel::Level(255),
            ];
            material.occlusion_texture = Some(self.joined(channels, texture, scene));
        }
        material.emissive = match emissive {
            Some((_, _, _, scale)) => [scale[0], scale[1], scale[2]],
            None => color("emissiveColor", 0.0),
        }
        .map(|value| value as f32);
        material.emissive_texture = emissive.map(|(_, _, texture, _)| self.texture(texture, scene));
        material.normal_texture = normal.map(|(_, _, texture, _)| self.texture(texture, scene));

        Made {
            index: Some(scene.add_material(material)),
            uv,
        }
    }

    /// The picture a texture shader reads, with how it repeats.
    fn picture(
        &mut self,
        root: &Prim,
        shader: &Prim,
        scene: &mut Scene,
        composer: &mut Composer,
        uv: &mut Option<String>,
    ) -> Option<(usize, Texture)> {
        if word(shader, "info:id") != Some("UsdUVTexture") {
            composer.warnings.insert(
                "a material is fed by something other than a picture, which was ignored".into(),
            );
            return None;
        }
        let Some(Input::Value(file)) = input(root, shader, "file") else {
            return None;
        };
        let file = file.text()?;
        let image = if let Some(image) = self.pictures.get(file) {
            *image
        } else {
            let read = if file.contains("<UDIM>") {
                Err("pictures in tiles (UDIM) are not supported".to_owned())
            } else {
                composer
                    .file(file)
                    .and_then(|bytes| Frame::decode(&bytes).map_err(|error| error.to_string()))
            };
            let image = match read {
                Ok(frame) => {
                    scene.images.push(Image {
                        width: frame.width,
                        height: frame.height,
                        rgba: frame.rgba,
                    });
                    Some(scene.images.len() - 1)
                }
                Err(error) => {
                    composer
                        .warnings
                        .insert(format!("the texture {file} was left out: {error}"));
                    None
                }
            };
            self.pictures.insert(file.to_owned(), image);
            image
        }?;

        // Which texture coordinates, through any placing on the way.
        let mut reader = input(root, shader, "st");
        for _ in 0..8 {
            let Some(Input::Texture { shader, .. }) = reader else {
                break;
            };
            if word(shader, "info:id") == Some("UsdTransform2d") {
                composer.warnings.insert(
                    "moving or turning a texture on its surface is not supported and was ignored"
                        .into(),
                );
                reader = input(root, shader, "in");
                continue;
            }
            if let Some(Input::Value(name)) = input(root, shader, "varname")
                && uv.is_none()
            {
                *uv = name.text().map(str::to_owned);
            }
            break;
        }
        let wrap = |name: &str| match input(root, shader, name) {
            Some(Input::Value(value)) => match value.text() {
                Some("mirror") => Wrap::MirroredRepeat,
                Some("clamp" | "black") => Wrap::ClampToEdge,
                _ => Wrap::Repeat,
            },
            _ => Wrap::Repeat,
        };
        let texture = Texture {
            image,
            wrap_u: wrap("wrapS"),
            wrap_v: wrap("wrapT"),
            smooth: true,
        };
        Some((image, texture))
    }

    fn texture(&mut self, texture: Texture, scene: &mut Scene) -> usize {
        *self.textures.entry(texture).or_insert_with(|| {
            scene.textures.push(texture);
            scene.textures.len() - 1
        })
    }

    /// A texture with each channel from where it is asked for. Pictures
    /// that already have everything in place are used as they are.
    fn joined(&mut self, channels: [Channel; 4], like: Texture, scene: &mut Scene) -> usize {
        let first = channels.iter().find_map(|channel| match channel {
            Channel::Of(image, _) => Some(*image),
            Channel::Level(_) => None,
        });
        let Some(first) = first else {
            return self.texture(like, scene);
        };
        // A channel at full in the picture is as good as one asked to be.
        let in_place = channels
            .iter()
            .enumerate()
            .all(|(index, channel)| match *channel {
                Channel::Of(image, from) => image == first && from == index,
                Channel::Level(level) => {
                    let pixels = scene.images[first].rgba.as_chunks::<4>().0;
                    pixels.iter().all(|pixel| pixel[index] == level)
                }
            });
        let image = if in_place {
            first
        } else if let Some(&image) = self.joined.get(&channels) {
            image
        } else {
            let (width, height) =
                channels
                    .iter()
                    .fold((1, 1), |(width, height), channel| match channel {
                        Channel::Of(image, _) => {
                            let image = &scene.images[*image];
                            (width.max(image.width), height.max(image.height))
                        }
                        Channel::Level(_) => (width, height),
                    });
            let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
            for y in 0..height {
                for x in 0..width {
                    rgba.extend(channels.map(|channel| match channel {
                        Channel::Level(level) => level,
                        Channel::Of(image, channel) => {
                            let image = &scene.images[image];
                            let column =
                                (u64::from(x) * u64::from(image.width) / u64::from(width)) as usize;
                            let row = (u64::from(y) * u64::from(image.height) / u64::from(height))
                                as usize;
                            image.rgba[(row * image.width as usize + column) * 4 + channel]
                        }
                    }));
                }
            }
            scene.images.push(Image {
                width,
                height,
                rgba,
            });
            self.joined.insert(channels, scene.images.len() - 1);
            scene.images.len() - 1
        };
        self.texture(Texture { image, ..like }, scene)
    }
}

/// The path of the material a prim is given, if it is given one, and
/// whether that holds for everything under it no matter what they say.
pub fn bound(prim: &Prim) -> Option<(String, bool)> {
    [
        "material:binding:preview",
        "material:binding",
        "material:binding:full",
    ]
    .iter()
    .find_map(|name| {
        let property = prim.properties.get(*name)?;
        let path = property.targets.items().into_iter().next()?;
        let strength: &BTreeMap<_, _> = &property.metadata;
        let is_strong =
            strength.get("bindMaterialAs").and_then(Value::text) == Some("strongerThanDescendants");
        Some((path, is_strong))
    })
}
