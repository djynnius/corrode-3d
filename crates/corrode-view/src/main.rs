//! Desktop launcher for the viewer.
//!
//! Android and the browser start the viewer through the library instead.

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn main() -> std::process::ExitCode {
    match corrode_view::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("corrode-view: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(any(target_arch = "wasm32", target_os = "android"))]
fn main() {}
