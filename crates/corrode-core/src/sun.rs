//! Where the sun is for a place, date and time, and how strong and what
//! colour daylight is under a clear sky.

use glam::Vec3;

/// Where the sun is in the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunPosition {
    /// Degrees clockwise from north: 90 is east, 180 south.
    pub azimuth_deg: f64,
    /// Degrees above the horizon; negative is below it.
    pub elevation_deg: f64,
}

/// Days from the start of 2000 (noon UTC on 1 January) to a moment.
fn days_since_2000(year: i32, month: u32, day: u32, hours_utc: f64) -> f64 {
    // The Julian day number of the date, by the usual integer formula.
    let (y, m) = if month <= 2 {
        (i64::from(year) - 1, i64::from(month) + 12)
    } else {
        (i64::from(year), i64::from(month))
    };
    let century = y.div_euclid(100);
    let julian = (365.25 * (y + 4716) as f64).floor()
        + (30.6001 * (m + 1) as f64).floor()
        + f64::from(day)
        + (2 - century + century.div_euclid(4)) as f64
        - 1524.5;
    julian + hours_utc / 24.0 - 2_451_545.0
}

/// Where the sun is, seen from a latitude and longitude in degrees (north
/// and east are positive), at a date and time in UTC.
///
/// Good to a few hundredths of a degree for dates within a century or two
/// of 2000, which is far finer than a set is ever lined up.
pub fn position(
    latitude_deg: f64,
    longitude_deg: f64,
    year: i32,
    month: u32,
    day: u32,
    hours_utc: f64,
) -> SunPosition {
    let n = days_since_2000(year, month, day, hours_utc);
    let mean_longitude = (280.460 + 0.985_647_4 * n).rem_euclid(360.0);
    let anomaly = (357.528 + 0.985_600_3 * n).rem_euclid(360.0).to_radians();
    let ecliptic =
        (mean_longitude + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
    let tilt = (23.439 - 0.000_000_4 * n).to_radians();
    let right_ascension = (tilt.cos() * ecliptic.sin()).atan2(ecliptic.cos());
    let declination = (tilt.sin() * ecliptic.sin()).asin();

    // Sidereal time at Greenwich, in hours, then at this longitude.
    let greenwich = (18.697_374_558 + 24.065_709_824_419_08 * n).rem_euclid(24.0);
    let local = (greenwich * 15.0 + longitude_deg).to_radians();
    let hour_angle = local - right_ascension;
    let latitude = latitude_deg.to_radians();

    let elevation = (latitude.sin() * declination.sin()
        + latitude.cos() * declination.cos() * hour_angle.cos())
    .clamp(-1.0, 1.0)
    .asin();
    let azimuth = (-hour_angle.sin())
        .atan2(declination.tan() * latitude.cos() - latitude.sin() * hour_angle.cos());
    SunPosition {
        azimuth_deg: azimuth.to_degrees().rem_euclid(360.0),
        elevation_deg: elevation.to_degrees(),
    }
}

impl SunPosition {
    /// The direction from the ground to the sun, in a world where Y is up
    /// and north lies `north_deg` degrees clockwise (seen from above) from
    /// the -Z axis. With north at -Z, east is +X.
    pub fn direction(&self, north_deg: f64) -> Vec3 {
        let around = (self.azimuth_deg + north_deg).to_radians();
        let up = self.elevation_deg.to_radians();
        Vec3::new(
            (around.sin() * up.cos()) as f32,
            up.sin() as f32,
            (-around.cos() * up.cos()) as f32,
        )
    }
}

/// Daylight under a clear sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daylight {
    /// Illuminance from the sun alone on a surface facing it, in lux.
    pub sun_lux: f64,
    /// The sun's colour, linear Rec.709, with a luminance of 1.
    pub sun_color: [f32; 3],
    /// Illuminance from the sky alone on level ground, in lux.
    pub sky_lux: f64,
    /// The sky's colour, linear Rec.709, with a luminance of 1.
    pub sky_color: [f32; 3],
}

fn luminance(color: [f64; 3]) -> f64 {
    0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]
}

fn of_luminance_one(color: [f64; 3]) -> [f32; 3] {
    let y = luminance(color).max(1e-9);
    color.map(|channel| (channel / y) as f32)
}

/// Daylight with the sun so many degrees above the horizon, by the
/// standard clear-sky figures lighting designers use (IES).
pub fn clear_sky(elevation_deg: f64) -> Daylight {
    // How much air the sunlight comes through, against straight down
    // (Kasten and Young).
    let high = elevation_deg.max(0.0);
    let air = 1.0 / (high.to_radians().sin() + 0.505_72 * (high + 6.079_95).powf(-1.6364));
    // The sun does not go out at once at the horizon: it is a disc half a
    // degree across, and the air bends its light.
    let risen = ((elevation_deg + 0.8) / 0.8).clamp(0.0, 1.0);
    let sun_lux = 127_500.0 * (-0.21 * air).exp() * risen;
    // Blue is scattered out of the beam more than red, the more so the
    // more air it crosses.
    let sun_color = of_luminance_one([0.065_f64, 0.13, 0.26].map(|depth| (-depth * air).exp()));

    let sky_lux = if elevation_deg > 0.0 {
        800.0 + 15_500.0 * elevation_deg.to_radians().sin().sqrt()
    } else {
        // Twilight: gone by the time the sun is six degrees down.
        800.0 * (elevation_deg / 1.1).exp()
    };
    // Blue by day, taking on the colour of the low sun towards dusk.
    let blue = [0.42, 0.62, 1.0];
    let warm = sun_color.map(f64::from);
    let dusk = (1.0 - elevation_deg / 12.0).clamp(0.0, 1.0) * 0.5;
    let sky_color = of_luminance_one([0, 1, 2].map(|c| blue[c] * (1.0 - dusk) + warm[c] * dusk));
    Daylight {
        sun_lux,
        sun_color,
        sky_lux,
        sky_color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(found: f64, wanted: f64, within: f64) -> bool {
        (found - wanted).abs() <= within
    }

    #[test]
    fn the_sun_is_where_almanacs_put_it() {
        // Greenwich at the 2026 summer solstice, at local solar noon:
        // due south, 90 - 51.48 + 23.44 degrees up.
        let noon = position(51.4779, 0.0, 2026, 6, 21, 12.0 + 1.9 / 60.0);
        assert!(near(noon.azimuth_deg, 180.0, 0.6), "{noon:?}");
        assert!(near(noon.elevation_deg, 61.96, 0.05), "{noon:?}");
        // And at the winter solstice, 23.44 below the equator's height.
        let winter = position(51.4779, 0.0, 2026, 12, 21, 12.0 - 2.0 / 60.0);
        assert!(near(winter.elevation_deg, 15.09, 0.05), "{winter:?}");

        // At an equinox the sun is overhead on the equator at noon, rises
        // due east and sets due west.
        let overhead = position(0.0, 0.0, 2026, 3, 20, 12.0 + 7.4 / 60.0);
        assert!(overhead.elevation_deg > 89.5, "{overhead:?}");
        let rising = position(0.0, 0.0, 2026, 3, 20, 6.0 + 7.4 / 60.0);
        assert!(near(rising.azimuth_deg, 90.0, 0.5), "{rising:?}");
        assert!(near(rising.elevation_deg, 0.0, 0.5), "{rising:?}");
        let setting = position(0.0, 0.0, 2026, 3, 20, 18.0 + 7.4 / 60.0);
        assert!(near(setting.azimuth_deg, 270.0, 0.5), "{setting:?}");

        // Los Angeles, 1 January 2000, 20:00 UTC (noon local): the almanac
        // gives azimuth 180.9 and elevation 32.9.
        let la = position(34.05, -118.25, 2000, 1, 1, 20.0);
        assert!(near(la.azimuth_deg, 180.9, 0.5), "{la:?}");
        assert!(near(la.elevation_deg, 32.9, 0.2), "{la:?}");
        // Sydney at the same moment: early morning, in the east-south-east.
        let sydney = position(-33.87, 151.21, 2000, 1, 1, 20.0);
        assert!(
            sydney.elevation_deg > 10.0 && sydney.elevation_deg < 30.0,
            "{sydney:?}"
        );
        assert!(
            sydney.azimuth_deg > 90.0 && sydney.azimuth_deg < 120.0,
            "{sydney:?}"
        );
        // Midnight sun in Tromso in June; no sun at all in December.
        assert!(position(69.65, 18.96, 2026, 6, 21, 23.0).elevation_deg > 0.0);
        assert!(position(69.65, 18.96, 2026, 12, 21, 11.0).elevation_deg < 0.0);
    }

    #[test]
    fn directions_follow_the_compass_of_the_set() {
        let south = SunPosition {
            azimuth_deg: 180.0,
            elevation_deg: 30.0,
        };
        // With north at -Z, south is +Z and east is +X.
        let to_sun = south.direction(0.0);
        assert!(
            (to_sun - Vec3::new(0.0, 0.5, 0.866)).length() < 1e-3,
            "{to_sun}"
        );
        let east = SunPosition {
            azimuth_deg: 90.0,
            elevation_deg: 0.0,
        };
        assert!((east.direction(0.0) - Vec3::X).length() < 1e-6);
        // Turn the set a quarter round: north is now +X, so east is +Z.
        assert!((east.direction(90.0) - Vec3::Z).length() < 1e-6);
        assert!((to_sun.length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn daylight_is_strong_and_white_at_noon_and_weak_and_warm_at_dusk() {
        let noon = clear_sky(60.0);
        // About a hundred thousand lux in the sun, and a tenth of that
        // again from the sky.
        assert!(
            noon.sun_lux > 95_000.0 && noon.sun_lux < 105_000.0,
            "{noon:?}"
        );
        assert!(
            noon.sky_lux > 13_000.0 && noon.sky_lux < 17_000.0,
            "{noon:?}"
        );
        let [r, _, b] = noon.sun_color;
        assert!(r / b < 1.35, "{noon:?}");
        assert!(noon.sky_color[2] > noon.sky_color[0] * 2.0);

        let low = clear_sky(3.0);
        assert!(low.sun_lux > 5_000.0 && low.sun_lux < 20_000.0, "{low:?}");
        let [r, g, b] = low.sun_color;
        assert!(r > g && g > b && r / b > 3.0, "{low:?}");
        // Colours carry no brightness of their own.
        for color in [noon.sun_color, noon.sky_color, low.sun_color, low.sky_color] {
            assert!((luminance(color.map(f64::from)) - 1.0).abs() < 1e-5);
        }

        // Brighter the higher the sun, all the way up.
        let mut last = 0.0;
        for elevation in [0.0, 1.0, 5.0, 20.0, 45.0, 90.0] {
            let lux = clear_sky(elevation).sun_lux;
            assert!(lux > last, "{elevation}: {lux}");
            last = lux;
        }
        // Gone below the horizon, with a little twilight left.
        let dusk = clear_sky(-3.0);
        assert_eq!(dusk.sun_lux, 0.0);
        assert!(dusk.sky_lux > 20.0 && dusk.sky_lux < 100.0, "{dusk:?}");
        assert!(clear_sky(-18.0).sky_lux < 0.001);
    }
}
