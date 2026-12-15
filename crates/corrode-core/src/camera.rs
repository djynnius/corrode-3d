//! Real cameras: sensor sizes, lenses, depth of field and exposure.
//!
//! Lengths inside the camera (sensor sizes, focal lengths, circles of
//! confusion) are in millimetres, as they are written on equipment.
//! Distances in the scene are in metres.

use crate::time::FrameRate;

/// The light-sensitive area of a camera, in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Filmback {
    pub width_mm: f64,
    pub height_mm: f64,
}

impl Filmback {
    /// Full-frame still photography, 36 x 24 mm.
    pub const FULL_FRAME: Self = Self::new(36.0, 24.0);
    /// Super 35, three-perforation, 24.89 x 14.00 mm.
    pub const SUPER_35: Self = Self::new(24.89, 14.0);

    pub const fn new(width_mm: f64, height_mm: f64) -> Self {
        Self {
            width_mm,
            height_mm,
        }
    }

    /// Width divided by height.
    pub fn aspect_ratio(self) -> f64 {
        self.width_mm / self.height_mm
    }

    /// Length of the diagonal in millimetres.
    pub fn diagonal_mm(self) -> f64 {
        self.width_mm.hypot(self.height_mm)
    }

    /// The part of the sensor used for a picture `aspect` times as wide as
    /// it is high: the largest area of that shape that fits on the sensor.
    ///
    /// A picture wider than the sensor uses its full width and loses the top
    /// and bottom; a narrower one uses the full height and loses the sides.
    pub fn framed(self, aspect: f64) -> Self {
        if aspect >= self.aspect_ratio() {
            Self::new(self.width_mm, self.width_mm / aspect)
        } else {
            Self::new(self.height_mm * aspect, self.height_mm)
        }
    }

    /// Horizontal field of view in degrees of the whole sensor, for a
    /// spherical lens focused at infinity.
    pub fn horizontal_fov_deg(self, focal_length_mm: f64) -> f64 {
        field_of_view(self.width_mm, focal_length_mm).to_degrees()
    }

    /// Vertical field of view in degrees of the whole sensor, for a
    /// spherical lens focused at infinity.
    pub fn vertical_fov_deg(self, focal_length_mm: f64) -> f64 {
        field_of_view(self.height_mm, focal_length_mm).to_degrees()
    }

    /// Vertical field of view in radians of a picture `aspect` times as wide
    /// as it is high.
    pub fn picture_vertical_fov(self, focal_length_mm: f64, aspect: f64) -> f64 {
        field_of_view(self.framed(aspect).height_mm, focal_length_mm)
    }

    /// The focal length in millimetres that gives a picture of the given
    /// shape this vertical field of view in radians.
    pub fn focal_length_for(self, vertical_fov: f64, aspect: f64) -> f64 {
        self.framed(aspect).height_mm / (2.0 * (vertical_fov * 0.5).tan())
    }

    /// The largest blur spot, in millimetres, that still looks sharp: the
    /// sensor's diagonal divided by 1500, a common convention.
    pub fn circle_of_confusion_mm(self) -> f64 {
        self.diagonal_mm() / 1500.0
    }
}

fn field_of_view(extent_mm: f64, focal_length_mm: f64) -> f64 {
    2.0 * (extent_mm / (2.0 * focal_length_mm)).atan()
}

/// The lens opening and focus that give a picture its depth of field.
///
/// Focus distance is measured from the lens. Field of view does not change
/// with focus (no focus breathing).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Focus {
    pub focal_length_mm: f64,
    /// The geometric aperture, focal length divided by the diameter of the
    /// opening. This sets depth of field. A lens marked in T-stops is very
    /// slightly wider than its marking suggests.
    pub f_stop: f64,
    /// Distance in metres from the lens to what is sharpest.
    pub distance_m: f64,
}

impl Focus {
    /// Diameter of the lens opening in millimetres.
    pub fn aperture_mm(self) -> f64 {
        self.focal_length_mm / self.f_stop
    }

    /// The focus distance in metres beyond which everything to infinity is
    /// acceptably sharp, for the given circle of confusion in millimetres.
    pub fn hyperfocal_m(self, circle_of_confusion_mm: f64) -> f64 {
        let f = self.focal_length_mm;
        (f * f / (self.f_stop * circle_of_confusion_mm) + f) / 1000.0
    }

    /// The nearest and farthest distances in metres that are acceptably
    /// sharp. The far limit is `None` when it reaches infinity.
    pub fn limits_m(self, circle_of_confusion_mm: f64) -> (f64, Option<f64>) {
        let f = self.focal_length_mm / 1000.0;
        let hyperfocal = self.hyperfocal_m(circle_of_confusion_mm);
        let s = self.distance_m;
        let near = s * (hyperfocal - f) / (hyperfocal + s - 2.0 * f);
        let far = (s < hyperfocal).then(|| s * (hyperfocal - f) / (hyperfocal - s));
        (near, far)
    }

    /// Diameter in millimetres, on the sensor, of the blur spot made by a
    /// point at `subject_m` metres from the lens.
    pub fn blur_mm(self, subject_m: f64) -> f64 {
        let f = self.focal_length_mm / 1000.0;
        let s = self.distance_m;
        self.aperture_mm() * f * (subject_m - s).abs() / (subject_m * (s - f))
    }

    /// The same lens as the renderer models it.
    pub fn thin_lens(self) -> ThinLens {
        let f = self.focal_length_mm / 1000.0;
        let s = self.distance_m;
        // The renderer keeps the field of view of a lens focused at
        // infinity. Widening the opening by s / (s - f) makes the blur on
        // the sensor match the thin lens formula exactly all the same.
        let radius = self.aperture_mm() / 2000.0 * s / (s - f);
        ThinLens {
            aperture_radius_m: radius as f32,
            focus_distance_m: s as f32,
            squeeze: 1.0,
        }
    }
}

/// A lens reduced to what the renderer needs for depth of field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThinLens {
    /// Radius in metres of the disc that rays pass through.
    pub aperture_radius_m: f32,
    /// Distance in metres from the lens to the plane in sharp focus.
    pub focus_distance_m: f32,
    /// How much an anamorphic lens squeezes the picture sideways: 1 for a
    /// spherical lens, 2 for a classic anamorphic. Blur across the picture
    /// is that many times narrower than blur up and down it, which is what
    /// makes out-of-focus lights into upright ovals.
    pub squeeze: f32,
}

/// How long the shutter is open for each frame, in seconds.
///
/// A 180 degree shutter at 24 frames per second is open for 1/48 s.
pub fn shutter_seconds(shutter_angle_degrees: f64, frame_rate: FrameRate) -> f64 {
    shutter_angle_degrees / 360.0 / frame_rate.as_f64()
}

/// Camera settings that decide how bright the picture is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExposureSettings {
    /// The lens's light transmission stop.
    pub t_stop: f64,
    /// How long the shutter is open, in seconds.
    pub shutter_seconds: f64,
    /// Sensor sensitivity (ISO or EI).
    pub iso: f64,
}

impl ExposureSettings {
    /// Exposure value at ISO 100: each step up halves the light recorded.
    pub fn ev100(self) -> f64 {
        (self.t_stop * self.t_stop / self.shutter_seconds * 100.0 / self.iso).log2()
    }

    /// What to multiply scene luminance in candela per square metre by, so
    /// that 1.0 is the brightest value the sensor records.
    ///
    /// This is the saturation-based sensitivity of ISO 12232, with the
    /// standard allowance of 0.65 for light lost in the lens. A grey card
    /// exposed as an incident light meter suggests lands near 12% of the
    /// maximum, leaving about half a stop of headroom above white paper.
    pub fn multiplier(self) -> f64 {
        1.0 / (1.2 * self.ev100().exp2())
    }

    /// The light in lux that an incident meter would call correct for these
    /// settings.
    pub fn metered_lux(self) -> f64 {
        // Calibration constant for flat-receptor incident meters.
        const C: f64 = 250.0;
        C * self.t_stop * self.t_stop / (self.shutter_seconds * self.iso)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn focal_length_of_half_the_width_gives_ninety_degrees() {
        assert!(close(
            Filmback::FULL_FRAME.horizontal_fov_deg(18.0),
            90.0,
            1e-9
        ));
        assert!(close(
            Filmback::FULL_FRAME.vertical_fov_deg(12.0),
            90.0,
            1e-9
        ));
    }

    #[test]
    fn fifty_millimetres_on_full_frame() {
        // 2 * atan(36 / 100) in degrees.
        let fov = Filmback::FULL_FRAME.horizontal_fov_deg(50.0);
        assert!(close(fov, 39.5978, 1e-4), "{fov}");
    }

    #[test]
    fn wide_pictures_crop_height_and_tall_ones_crop_width() {
        let back = Filmback::FULL_FRAME;
        assert_eq!(back.framed(1.5), back);
        let wide = back.framed(2.4);
        assert!(close(wide.width_mm, 36.0, 1e-12) && close(wide.height_mm, 15.0, 1e-12));
        let square = back.framed(1.0);
        assert!(close(square.width_mm, 24.0, 1e-12) && close(square.height_mm, 24.0, 1e-12));
    }

    #[test]
    fn focal_length_and_field_of_view_are_inverses() {
        let back = Filmback::SUPER_35;
        for aspect in [1.0, 1.78, 2.39] {
            for focal in [18.0, 35.0, 85.0, 200.0] {
                let fov = back.picture_vertical_fov(focal, aspect);
                assert!(close(back.focal_length_for(fov, aspect), focal, 1e-9));
            }
        }
    }

    #[test]
    fn depth_of_field_matches_the_textbook() {
        // A 50 mm lens at f/2.8 focused at 3 m, with a 0.03 mm circle of
        // confusion. Worked by hand from the standard formulas:
        //   H = 50^2 / (2.8 * 0.03) + 50 = 29811.9 mm
        //   near = 3000 (H - 50) / (H + 3000 - 100) = 2729.5 mm
        //   far  = 3000 (H - 50) / (H - 3000)       = 3330.1 mm
        let focus = Focus {
            focal_length_mm: 50.0,
            f_stop: 2.8,
            distance_m: 3.0,
        };
        assert!(close(focus.hyperfocal_m(0.03), 29.8119, 1e-4));
        let (near, far) = focus.limits_m(0.03);
        assert!(close(near, 2.7295, 1e-4), "{near}");
        assert!(close(far.unwrap(), 3.3301, 1e-4), "{far:?}");
    }

    #[test]
    fn blur_at_the_limits_equals_the_circle_of_confusion() {
        let focus = Focus {
            focal_length_mm: 85.0,
            f_stop: 2.0,
            distance_m: 4.0,
        };
        let circle = 0.025;
        let (near, far) = focus.limits_m(circle);
        assert!(close(focus.blur_mm(near), circle, 1e-9));
        assert!(close(focus.blur_mm(far.unwrap()), circle, 1e-9));
        assert!(close(focus.blur_mm(4.0), 0.0, 1e-12));
    }

    #[test]
    fn focusing_at_the_hyperfocal_distance_reaches_infinity() {
        let focus = Focus {
            focal_length_mm: 24.0,
            f_stop: 8.0,
            distance_m: 0.0,
        };
        let hyperfocal = focus.hyperfocal_m(0.03);
        let at = Focus {
            distance_m: hyperfocal,
            ..focus
        };
        let (near, far) = at.limits_m(0.03);
        assert_eq!(far, None);
        // Everything from half the hyperfocal distance outward is sharp.
        assert!(close(near, hyperfocal / 2.0, 1e-9));
    }

    #[test]
    fn shutter_time() {
        assert!(close(
            shutter_seconds(180.0, FrameRate::FPS_24),
            1.0 / 48.0,
            1e-15
        ));
        assert!(close(
            shutter_seconds(90.0, FrameRate::FPS_25),
            1.0 / 100.0,
            1e-15
        ));
    }

    #[test]
    fn exposure_value() {
        // f/16 at 1/125 s and ISO 100 is close to EV 15, the "sunny 16" rule.
        let sunny = ExposureSettings {
            t_stop: 16.0,
            shutter_seconds: 1.0 / 125.0,
            iso: 100.0,
        };
        assert!(close(sunny.ev100(), 14.966, 1e-3));
        // Doubling the ISO or opening one stop lowers it by one.
        assert!(close(
            ExposureSettings {
                iso: 200.0,
                ..sunny
            }
            .ev100(),
            sunny.ev100() - 1.0,
            1e-12
        ));
        assert!(close(
            ExposureSettings {
                t_stop: 16.0 / 2.0_f64.sqrt(),
                ..sunny
            }
            .ev100(),
            sunny.ev100() - 1.0,
            1e-12
        ));
    }

    #[test]
    fn a_metered_grey_card_lands_near_twelve_percent() {
        let settings = ExposureSettings {
            t_stop: 2.8,
            shutter_seconds: 1.0 / 48.0,
            iso: 800.0,
        };
        // A matte 18% card under the metered light.
        let luminance = 0.18 * settings.metered_lux() / std::f64::consts::PI;
        let recorded = luminance * settings.multiplier();
        assert!(close(recorded, 0.119, 1e-3), "{recorded}");
    }
}
