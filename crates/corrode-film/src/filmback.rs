//! The light-sensitive area of a camera, and the field of view it gives.

/// The active sensor or film area of a camera, in millimetres.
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

    /// Horizontal field of view in degrees for a spherical lens focused at
    /// infinity.
    pub fn horizontal_fov_deg(self, focal_length_mm: f64) -> f64 {
        field_of_view_deg(self.width_mm, focal_length_mm)
    }

    /// Vertical field of view in degrees for a spherical lens focused at
    /// infinity.
    pub fn vertical_fov_deg(self, focal_length_mm: f64) -> f64 {
        field_of_view_deg(self.height_mm, focal_length_mm)
    }
}

fn field_of_view_deg(extent_mm: f64, focal_length_mm: f64) -> f64 {
    (2.0 * (extent_mm / (2.0 * focal_length_mm)).atan()).to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn focal_length_of_half_the_width_gives_ninety_degrees() {
        assert!(close(Filmback::FULL_FRAME.horizontal_fov_deg(18.0), 90.0));
        assert!(close(Filmback::FULL_FRAME.vertical_fov_deg(12.0), 90.0));
    }

    #[test]
    fn fifty_millimetres_on_full_frame() {
        // 2 * atan(36 / 100) in degrees.
        let fov = Filmback::FULL_FRAME.horizontal_fov_deg(50.0);
        assert!((fov - 39.5978).abs() < 1e-4, "{fov}");
    }

    #[test]
    fn longer_lenses_see_less() {
        let back = Filmback::SUPER_35;
        assert!(back.horizontal_fov_deg(85.0) < back.horizontal_fov_deg(35.0));
    }

    #[test]
    fn aspect_ratio() {
        assert!(close(Filmback::FULL_FRAME.aspect_ratio(), 1.5));
    }
}
