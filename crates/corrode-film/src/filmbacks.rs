//! Named film and sensor formats.
//!
//! These are the long-standing film formats and generic digital sensor
//! classes, whose sizes are fixed by standards or convention. Individual
//! camera models and their recording modes are not listed yet; give their
//! size directly as `WIDTHxHEIGHT` in millimetres.

use corrode_core::camera::Filmback;

/// A film or sensor format with a name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NamedFilmback {
    /// Short name used on the command line.
    pub id: &'static str,
    pub description: &'static str,
    pub filmback: Filmback,
}

const fn entry(
    id: &'static str,
    description: &'static str,
    width: f64,
    height: f64,
) -> NamedFilmback {
    NamedFilmback {
        id,
        description,
        filmback: Filmback::new(width, height),
    }
}

/// Every built-in format.
pub const FILMBACKS: &[NamedFilmback] = &[
    entry(
        "full-frame",
        "Full frame, 35 mm still photography",
        36.0,
        24.0,
    ),
    entry("super-35", "Super 35, 3-perforation", 24.89, 14.0),
    entry("super-35-4perf", "Super 35, 4-perforation", 24.89, 18.66),
    entry("academy", "Academy 35 mm", 21.95, 16.0),
    entry(
        "vistavision",
        "VistaVision, 8-perforation 35 mm",
        37.72,
        24.92,
    ),
    entry("super-16", "Super 16", 12.52, 7.41),
    entry("65mm-5perf", "65 mm, 5-perforation", 52.63, 23.01),
    entry("imax", "IMAX, 15-perforation 65 mm", 70.41, 52.63),
    entry("aps-c", "APS-C digital sensor", 23.6, 15.7),
    entry(
        "micro-four-thirds",
        "Micro Four Thirds digital sensor",
        17.3,
        13.0,
    ),
    entry("one-inch", "1-inch type digital sensor", 13.2, 8.8),
];

/// The format used when none is asked for.
pub const DEFAULT: &str = "full-frame";

/// Why a filmback could not be understood.
#[derive(Debug, PartialEq)]
pub struct UnknownFilmback(pub String);

impl std::fmt::Display for UnknownFilmback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = FILMBACKS.iter().map(|entry| entry.id).collect();
        write!(
            f,
            "\"{}\" is not a known filmback. Use one of {}, or a size in millimetres such as 27.99x19.22.",
            self.0,
            names.join(", ")
        )
    }
}

impl std::error::Error for UnknownFilmback {}

/// Find a filmback by name, or read one written as `WIDTHxHEIGHT` in
/// millimetres.
pub fn parse(text: &str) -> Result<Filmback, UnknownFilmback> {
    let wanted = text.trim().to_ascii_lowercase();
    if let Some(found) = FILMBACKS.iter().find(|entry| entry.id == wanted) {
        return Ok(found.filmback);
    }
    let size = wanted.split_once('x').and_then(|(width, height)| {
        let width: f64 = width.trim().parse().ok()?;
        let height: f64 = height.trim().parse().ok()?;
        (width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite())
            .then(|| Filmback::new(width, height))
    });
    size.ok_or_else(|| UnknownFilmback(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_formats_by_name() {
        assert_eq!(parse("full-frame"), Ok(Filmback::FULL_FRAME));
        assert_eq!(parse(" Super-35 "), Ok(Filmback::SUPER_35));
        assert_eq!(parse(DEFAULT), Ok(Filmback::FULL_FRAME));
    }

    #[test]
    fn reads_sizes_in_millimetres() {
        assert_eq!(parse("27.99x19.22"), Ok(Filmback::new(27.99, 19.22)));
        assert_eq!(parse("36 x 24"), Ok(Filmback::FULL_FRAME));
    }

    #[test]
    fn rejects_nonsense_and_says_what_is_allowed() {
        for text in ["imaxx", "36x", "0x24", "-36x24", "x", "infxinf"] {
            let error = parse(text).unwrap_err();
            let message = error.to_string();
            assert!(
                message.contains("super-35") && message.contains("millimetres"),
                "{message}"
            );
        }
    }

    #[test]
    fn names_are_unique_and_sizes_are_landscape() {
        for (index, entry) in FILMBACKS.iter().enumerate() {
            assert!(
                entry.filmback.width_mm > entry.filmback.height_mm,
                "{}",
                entry.id
            );
            assert!(FILMBACKS[..index].iter().all(|other| other.id != entry.id));
        }
    }
}
