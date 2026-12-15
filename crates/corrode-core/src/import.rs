//! Reading a scene from a file of any kind that is understood.

use std::path::Path;

pub use crate::gltf_import::{ImportError, Imported};
use crate::{gltf_import, usd};

/// The endings of files that can be read, for messages.
pub const KINDS: &str = ".glb, .gltf, .usd, .usda, .usdc or .usdz";

/// Read a glTF or USD file, along with any files it refers to.
pub fn load(path: impl AsRef<Path>) -> Result<Imported, ImportError> {
    let path = path.as_ref();
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    if ending.to_string_lossy().starts_with("usd") {
        usd::load(path)
    } else {
        gltf_import::load(path)
    }
}

/// Read a glTF or USD file from memory. It must hold everything it needs:
/// a `.glb`, a `.gltf` with everything embedded, a `.usdz`, or another USD
/// file that refers to no others.
pub fn load_slice(bytes: &[u8]) -> Result<Imported, ImportError> {
    if usd::is_usd(bytes) {
        usd::load_slice(bytes)
    } else {
        gltf_import::load_slice(bytes)
    }
}
