//! Reading USD files (`.usd`, `.usda`, `.usdc` and `.usdz`) into a
//! [`Scene`](crate::scene::Scene), without the USD library.
//!
//! Layers, references, payloads, inherits and variants are put together as
//! USD says, then meshes, simple shapes, preview materials, cameras and
//! lights are taken from the result at the scene's first moment.

mod archive;
mod binary;
mod compose;
mod convert;
mod layer;
mod material;
mod mesh;
mod text;

use std::path::Path;

use crate::gltf_import::{ImportError, Imported};

/// Whether these are the first bytes of a USD file of any kind.
pub fn is_usd(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PXR-USDC")
        || bytes.starts_with(b"#usda")
        || bytes.starts_with(b"PK\x03\x04")
}

/// Read a USD file, along with any files it refers to.
pub fn load(path: impl AsRef<Path>) -> Result<Imported, ImportError> {
    let path = path.as_ref();
    let fail =
        |error: String| ImportError::new(format!("could not read {}: {error}", path.display()));
    let bytes = std::fs::read(path).map_err(|error| fail(error.to_string()))?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut open = |file: &str| std::fs::read(folder.join(file)).map_err(|error| error.to_string());
    convert::read(&name, &bytes, &mut open).map_err(fail)
}

/// Read a USD file from memory. A `.usdz` holds all it needs; files that
/// any other kind refers to are left out, with a warning.
pub fn load_slice(bytes: &[u8]) -> Result<Imported, ImportError> {
    let mut open = |_: &str| Err("there is no folder to read it from".to_owned());
    convert::read("scene.usdz", bytes, &mut open)
        .map_err(|error| ImportError::new(format!("could not read the USD data: {error}")))
}
