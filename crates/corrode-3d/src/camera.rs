use corrode_core::camera::{Filmback, Focus};
use corrode_core::glam::Vec3;
use corrode_core::scene::{Projection, View, rotation_looking_along};

/// The nearest a camera sees, in metres.
const NEAR: f32 = 0.05;

/// A camera: where it stands, what it looks at, and its lens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    position: Vec3,
    target: Vec3,
    up: Vec3,
    lens_mm: f64,
    sensor: Filmback,
    /// Distance in focus, or what is looked at.
    focus_m: Option<f64>,
    f_stop: Option<f64>,
    /// A view from elsewhere, such as a camera in a file.
    fixed: Option<View>,
}

impl Camera {
    /// A camera at `position` looking at `target`, with a 35 mm lens on a
    /// full-frame sensor and everything in focus.
    pub fn new(position: [f32; 3], target: [f32; 3]) -> Self {
        Self {
            position: position.into(),
            target: target.into(),
            up: Vec3::Y,
            lens_mm: 35.0,
            sensor: Filmback {
                width_mm: 36.0,
                height_mm: 24.0,
            },
            focus_m: None,
            f_stop: None,
            fixed: None,
        }
    }

    pub(crate) fn from_view(view: View) -> Self {
        Self {
            fixed: Some(view),
            ..Self::new(
                view.position.into(),
                (view.position + view.rotation * Vec3::NEG_Z).into(),
            )
        }
    }

    /// Stand somewhere else and look at something else.
    pub fn aim(&mut self, position: [f32; 3], target: [f32; 3]) {
        (self.position, self.target) = (position.into(), target.into());
        if let Some(view) = &mut self.fixed {
            view.position = self.position;
            view.rotation = rotation_looking_along(self.target - self.position, self.up);
        }
    }

    /// Change the lens, by its focal length in millimetres.
    pub fn set_lens(&mut self, focal_length_mm: f64) {
        self.lens_mm = focal_length_mm.max(1.0);
        self.fixed = None;
    }

    /// Change the sensor, by its size in millimetres. `corrode filmbacks`
    /// lists those of common cameras.
    pub fn set_sensor(&mut self, width_mm: f64, height_mm: f64) {
        self.sensor = Filmback {
            width_mm: width_mm.max(1.0),
            height_mm: height_mm.max(1.0),
        };
        self.fixed = None;
    }

    /// Open the lens to an f-stop, which throws what is not at the focus
    /// distance out of focus. With no distance, what is looked at is sharp.
    pub fn set_focus(&mut self, f_stop: f64, distance_m: Option<f64>) {
        (self.f_stop, self.focus_m) = (Some(f_stop.max(0.1)), distance_m);
    }

    /// As [`Camera::set_lens`], for building a camera in one go.
    #[must_use]
    pub fn with_lens(mut self, focal_length_mm: f64) -> Self {
        self.set_lens(focal_length_mm);
        self
    }

    /// As [`Camera::set_focus`], for building a camera in one go.
    #[must_use]
    pub fn with_focus(mut self, f_stop: f64, distance_m: Option<f64>) -> Self {
        self.set_focus(f_stop, distance_m);
        self
    }

    pub fn position(&self) -> [f32; 3] {
        self.position.into()
    }

    pub fn target(&self) -> [f32; 3] {
        self.target.into()
    }

    /// What the camera sees in a picture `aspect` times as wide as it is
    /// high.
    pub fn view(&self, aspect: f64) -> View {
        let mut view = self.fixed.unwrap_or_else(|| View {
            position: self.position,
            rotation: rotation_looking_along(self.target - self.position, self.up),
            projection: Projection::Perspective {
                yfov: self.sensor.picture_vertical_fov(self.lens_mm, aspect) as f32,
                znear: NEAR,
            },
            lens: None,
        });
        if let (Some(f_stop), Projection::Perspective { yfov, .. }) = (self.f_stop, view.projection)
        {
            let focal_length_mm = if self.fixed.is_some() {
                self.sensor.focal_length_for(f64::from(yfov), aspect)
            } else {
                self.lens_mm
            };
            let distance = f64::from(self.position.distance(self.target));
            let focus = Focus {
                focal_length_mm,
                f_stop,
                // No lens focuses nearer than its own focal length.
                distance_m: self
                    .focus_m
                    .unwrap_or(distance)
                    .max(focal_length_mm / 1000.0 * 1.5),
            };
            view.lens = Some(focus.thin_lens());
        }
        view
    }
}
