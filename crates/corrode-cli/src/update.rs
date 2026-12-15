//! `corrode update`: replace the installed programs with a newer release.
//!
//! The download is checked against the release's checksums and tried out
//! before anything is replaced, so a failed update leaves what was there.
//! Fetching and unpacking are left to `curl` and `tar`, which every system
//! there is a release for comes with.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::Report;

const REPO: &str = "djynnius/corrode-3d";

#[derive(clap::Args)]
pub struct UpdateArgs {
    /// Only say whether there is a newer release; change nothing
    #[arg(long)]
    check: bool,

    /// Install this release, such as v0.1.0, even if it is older
    #[arg(long, value_name = "VERSION", conflicts_with = "check")]
    to: Option<String>,
}

#[derive(Serialize)]
pub struct Outcome {
    /// The version that ran this command.
    current: &'static str,
    /// The latest release, or the one asked for.
    release: String,
    /// Whether that release is newer than this version.
    newer: bool,
    /// Whether the programs were replaced.
    updated: bool,
    /// The folder the programs are in, when they were replaced.
    folder: Option<String>,
}

impl Report for Outcome {
    fn print_text(&self) {
        let Self {
            current, release, ..
        } = self;
        if let Some(folder) = &self.folder {
            println!("Replaced corrode {current} with {release} in {folder}.");
        } else if self.newer {
            println!("There is a newer release: {release} (this is {current}).");
            println!("Run `corrode update` to install it.");
        } else {
            println!("Nothing to update: this is {current} and the latest release is {release}.");
        }
    }
}

/// The numbers of a version such as `0.1.0`, to compare by.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

/// A release's version, from its tag or from what a person typed.
fn version_of(tag: &str) -> Result<String, String> {
    let version = tag.trim().trim_start_matches('v');
    match numbers(version) {
        Some(_) => Ok(version.to_owned()),
        None => Err(format!(
            "\"{tag}\" is not a release; they are named like v0.1.0"
        )),
    }
}

/// `curl` or `tar`. Windows has its own, which are not always the first
/// found there, and only its own `tar` opens zip files.
fn tool(name: &str) -> Command {
    let own = std::env::var_os("SystemRoot")
        .filter(|_| cfg!(windows))
        .map(|root| {
            Path::new(&root)
                .join("System32")
                .join(format!("{name}.exe"))
        })
        .filter(|path| path.exists());
    Command::new(own.unwrap_or_else(|| name.into()))
}

/// Run a tool, giving what it printed or why it failed.
fn output_of(mut command: Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .map_err(|error| format!("could not run {name}, which updating needs: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let said = String::from_utf8_lossy(&output.stderr);
        Err(format!("{name} failed: {}", said.trim()))
    }
}

/// Where releases come from.
struct Source {
    repo: String,
    /// An address to download from instead of GitHub.
    base: Option<String>,
}

impl Source {
    /// The same settings as the install scripts take.
    fn from_environment() -> Self {
        let setting = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        Self {
            repo: setting("CORRODE_REPO").unwrap_or_else(|| REPO.into()),
            base: setting("CORRODE_BASE_URL"),
        }
    }

    fn curl(&self) -> Command {
        let mut curl = tool("curl");
        curl.args(["-fsSL", "--connect-timeout", "20"]);
        if self.base.is_none() {
            curl.args(["--proto", "=https"]);
        }
        curl
    }

    /// GitHub sends the address of the latest release on to its tag's.
    fn latest(&self) -> Result<String, String> {
        let mut curl = self.curl();
        curl.args(["-I", "-o", if cfg!(windows) { "NUL" } else { "/dev/null" }])
            .args(["-w", "%{url_effective}"])
            .arg(format!("https://github.com/{}/releases/latest", self.repo));
        let address = output_of(curl)
            .map_err(|error| format!("could not find the latest release: {error}"))?;
        match address.trim().split_once("/releases/tag/") {
            Some((_, tag)) => version_of(tag),
            None => Err(format!("{} has no releases yet", self.repo)),
        }
    }

    fn fetch(&self, version: &str, file: &str, to: &Path) -> Result<(), String> {
        let base = match &self.base {
            Some(base) => base.trim_end_matches('/').to_owned(),
            None => format!(
                "https://github.com/{}/releases/download/v{version}",
                self.repo
            ),
        };
        let mut curl = self.curl();
        curl.arg("-o").arg(to).arg(format!("{base}/{file}"));
        output_of(curl)
            .map(|_| ())
            .map_err(|error| format!("could not download {file} of {version}: {error}"))
    }
}

/// The release build for this machine, and the file it comes in.
fn build() -> Result<(&'static str, String), String> {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        (os, arch) => return Err(format!("there are no releases for {os} on {arch}")),
    };
    let end = if cfg!(windows) { "zip" } else { "tar.gz" };
    Ok((target, format!("corrode-{target}.{end}")))
}

/// The program to replace, unless it is somebody else's to update.
fn installed() -> Result<PathBuf, String> {
    let failed = |error| format!("could not tell where corrode is installed: {error}");
    let mut program = std::env::current_exe().map_err(failed)?;
    if !cfg!(windows) {
        program = program.canonicalize().map_err(failed)?;
    }
    let folder = program.parent().unwrap_or(Path::new("."));
    if folder.join(".cargo-lock").exists() {
        return Err("this corrode was built from source; build it again to update it".into());
    }
    let by_cargo = folder
        .parent()
        .and_then(|root| std::fs::read_to_string(root.join(".crates.toml")).ok())
        .is_some_and(|list| list.contains("\"corrode-cli "));
    if by_cargo {
        return Err(
            "this corrode was installed by cargo; update it with: cargo install corrode-cli \
             corrode-view"
                .into(),
        );
    }
    Ok(program)
}

/// Check a download against the release's list of checksums.
fn verify(archive: &Path, name: &str, sums: &str) -> Result<(), String> {
    let expected = sums
        .lines()
        .filter_map(|line| line.split_once(char::is_whitespace))
        .find(|(_, file)| file.trim().trim_start_matches('*') == name)
        .map(|(sum, _)| sum.to_lowercase())
        .ok_or_else(|| format!("{name} is not listed in SHA256SUMS"))?;
    let bytes = std::fs::read(archive)
        .map_err(|error| format!("could not read {}: {error}", archive.display()))?;
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch for {name}; the download may be corrupt"
        ))
    }
}

/// Put a new program where an old one is, which may be running.
fn replace(new: &Path, old: &Path) -> Result<(), String> {
    let failed = |error| format!("could not replace {}: {error}", old.display());
    if !cfg!(windows) || !old.exists() {
        return std::fs::rename(new, old).map_err(failed);
    }
    // Windows lets a running program be renamed, but not replaced or
    // removed: what stays behind goes at the next update.
    let aside = old.with_extension("old.exe");
    let _ = std::fs::remove_file(&aside);
    std::fs::rename(old, &aside).map_err(failed)?;
    if let Err(error) = std::fs::rename(new, old) {
        let _ = std::fs::rename(&aside, old);
        return Err(failed(error));
    }
    let _ = std::fs::remove_file(&aside);
    Ok(())
}

/// Download a release into `work`, check it, and replace the programs.
fn install(source: &Source, version: &str, program: &Path, work: &Path) -> Result<(), String> {
    let (target, name) = build()?;
    let archive = work.join(&name);
    let sums = work.join("SHA256SUMS");
    source.fetch(version, &name, &archive)?;
    source.fetch(version, "SHA256SUMS", &sums)?;
    let sums = std::fs::read_to_string(&sums)
        .map_err(|error| format!("could not read SHA256SUMS: {error}"))?;
    verify(&archive, &name, &sums)?;

    let mut tar = tool("tar");
    tar.current_dir(work).arg("-xf").arg(&name);
    output_of(tar)?;
    let unpacked = work.join(format!("corrode-{target}"));
    let end = std::env::consts::EXE_SUFFIX;
    let new = unpacked.join(format!("corrode{end}"));
    let mut trial = Command::new(&new);
    trial.arg("--version");
    output_of(trial).map_err(|error| format!("release {version} does not run here: {error}"))?;

    // This program goes last, so that a failure can be tried again.
    let viewer = format!("corrode-view{end}");
    replace(&unpacked.join(&viewer), &program.with_file_name(&viewer))?;
    replace(&new, program)
}

pub fn run(args: &UpdateArgs) -> Result<Outcome, String> {
    let current = corrode_core::VERSION;
    let source = Source::from_environment();
    let release = match &args.to {
        Some(tag) => version_of(tag)?,
        None => source.latest()?,
    };
    let newer = numbers(&release) > numbers(current);
    let mut outcome = Outcome {
        current,
        release,
        newer,
        updated: false,
        folder: None,
    };
    if args.check || (args.to.is_none() && !newer) {
        return Ok(outcome);
    }
    let program = installed()?;
    let folder = program.parent().unwrap_or(Path::new("."));
    // Beside the programs, so that the new ones can be moved into place.
    let work = folder.join(format!(".corrode-update-{}", std::process::id()));
    std::fs::create_dir(&work)
        .map_err(|error| format!("could not write to {}: {error}", folder.display()))?;
    let result = install(&source, &outcome.release, &program, &work);
    let _ = std::fs::remove_dir_all(&work);
    result?;
    outcome.updated = true;
    outcome.folder = Some(folder.display().to_string());
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number_and_tags_are_checked() {
        assert!(numbers("0.10.0") > numbers("0.9.3"));
        assert!(numbers("1.0.0") > numbers("0.99.99"));
        assert_eq!(version_of("v0.1.2").unwrap(), "0.1.2");
        for wrong in ["", "v1", "v1.2", "v1.2.3.4", "v1.2.x", "../v1.2.3"] {
            assert!(version_of(wrong).is_err(), "{wrong}");
        }
        assert!(numbers(corrode_core::VERSION).is_some());
    }
}
