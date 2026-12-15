//! Desktop launcher for the viewer.
//!
//! Android and the browser start the viewer through the library instead.

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
const HELP: &str = "\
Usage: corrode-view [FILE] [OPTIONS]

Plays a project (.json) shot by shot, or shows a glTF or USD scene.
With no file it plays the small example film.

Options:
  --shot ID         Start at this shot
  --frame N         Start at this frame of the film (after --shot: of the shot)
  --overlay AMOUNT  Lay the shot's reference over the picture, 0 to 1
  --free            Start looking around rather than through the shot's camera
  --no-bars         Show only the picture
  --files           Start with the list of files to open
  --snapshot FILE   Write what the window would show as a PNG and stop.
                    Needs no display.
  --width N         Width of the snapshot (default 1280)
  --height N        Height of the snapshot (default 720)
  --samples N       Make the snapshot with the reference renderer
  -h, --help        Show this

Keys: space play/stop, left/right frame, up/down shot, home/end,
C camera, O reference overlay, [ and ] its strength, R renderer, H bars,
N write a note on the frame, F list files to open (or drop one on the window).
Drag to look around, right-drag to slide, wheel to come closer.";

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn run() -> Result<(), String> {
    use corrode_view::player::Action;

    let mut file = None;
    let (mut shot, mut frame, mut overlay) = (None, None, None);
    let (mut free, mut bars, mut files) = (false, true, false);
    let mut snapshot = None;
    let (mut width, mut height, mut samples) = (1280_u32, 720_u32, 0_u32);

    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        let Some(flag) = argument.to_str().filter(|text| text.starts_with('-')) else {
            if file.replace(std::path::PathBuf::from(&argument)).is_some() {
                return Err("give one file to open".into());
            }
            continue;
        };
        let mut value = || {
            arguments
                .next()
                .and_then(|value| value.into_string().ok())
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        fn number<T: std::str::FromStr>(flag: &str, text: String) -> Result<T, String> {
            text.parse()
                .map_err(|_| format!("{flag}: \"{text}\" is not a number it can use"))
        }
        match flag {
            "-h" | "--help" => {
                print_line(HELP);
                return Ok(());
            }
            "--shot" => shot = Some(value()?),
            "--frame" => frame = Some(number::<u64>(flag, value()?)?),
            "--overlay" => overlay = Some(number::<f32>(flag, value()?)?),
            "--free" => free = true,
            "--files" => files = true,
            "--no-bars" => bars = false,
            "--snapshot" => snapshot = Some(std::path::PathBuf::from(value()?)),
            "--width" => width = number(flag, value()?)?,
            "--height" => height = number(flag, value()?)?,
            "--samples" => samples = number(flag, value()?)?,
            _ => return Err(format!("unknown option {flag}. Try --help.")),
        }
    }
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return Err("--width and --height must be from 1 to 8192".into());
    }

    let mut player = match &file {
        Some(path) => corrode_view::open(path)?,
        None => corrode_view::example(),
    };
    if let Some(shot) = &shot {
        player.seek_shot(shot)?;
    }
    if let Some(frame) = frame {
        player.seek(player.frame() + frame);
    }
    if let Some(overlay) = overlay {
        if !(0.0..=1.0).contains(&overlay) {
            return Err("--overlay must be from 0 to 1".into());
        }
        player.set_overlay(overlay);
    }
    player.hud = bars;
    if files {
        player.act(Action::Open);
    }

    let Some(output) = snapshot else {
        if free {
            // There is a view to leave only once a frame has been shown.
            player.look(width as f32 / height as f32);
            player.act(Action::Camera);
        }
        return corrode_view::run(player).map_err(|error| error.to_string());
    };

    use corrode_core::gpu::{self, Gpu};
    let instance = gpu::instance(None);
    let gpu = pollster::block_on(Gpu::new(&instance, None)).map_err(|error| error.to_string())?;
    if free {
        // Look from a little to one side, so that it shows.
        player.look(width as f32 / height as f32);
        if let Some(orbit) = player.orbit() {
            orbit.turn(0.15, -0.08);
            orbit.zoom(1.25);
        }
    }
    let picture = corrode_view::screen::snapshot(&gpu, &mut player, width, height, samples)?;
    let png = picture.to_png().map_err(|error| error.to_string())?;
    std::fs::write(&output, png)
        .map_err(|error| format!("could not write {}: {error}", output.display()))?;
    print_line(&format!("Wrote {} ({width}x{height}).", output.display()));
    Ok(())
}

/// Print a line, unless whoever was reading has stopped, as `head` does.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn print_line(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{line}");
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn main() -> std::process::ExitCode {
    let _ = env_logger::builder()
        .filter_level(log::LevelFilter::Warn)
        .parse_default_env()
        .try_init();
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("corrode-view: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(any(target_arch = "wasm32", target_os = "android"))]
fn main() {}
