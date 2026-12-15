//! Desktop launcher for the viewer.
//!
//! Usage: `corrode-view [scene.glb]`. With no file it shows a small built-in
//! scene. Android and the browser start the viewer through the library
//! instead.

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    use corrode_core::gltf_import;
    use corrode_core::scene::Scene;

    let mut arguments = std::env::args_os().skip(1);
    let scene = match arguments.next() {
        Some(flag) if flag == "--help" || flag == "-h" => {
            println!("Usage: corrode-view [scene.glb]");
            println!("Shows a glTF file, or a small built-in scene if none is given.");
            return ExitCode::SUCCESS;
        }
        Some(path) => match gltf_import::load(&path) {
            Ok(imported) => {
                for warning in &imported.warnings {
                    eprintln!("corrode-view: warning: {warning}");
                }
                imported.scene
            }
            Err(error) => {
                eprintln!("corrode-view: {error}");
                return ExitCode::FAILURE;
            }
        },
        None => Scene::demo(),
    };

    match corrode_view::run(scene) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("corrode-view: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(any(target_arch = "wasm32", target_os = "android"))]
fn main() {}
