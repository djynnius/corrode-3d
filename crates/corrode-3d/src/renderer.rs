use corrode_core::gpu::Gpu;
use corrode_core::grade::Lut;
use corrode_core::render::{RenderSettings, Renderer as Preview, SceneGpu};
use corrode_core::scene::{Scene as RawScene, View};
use corrode_core::trace::{Accumulation, TraceScene, TraceSettings, Tracer};
use corrode_core::wgpu;

use crate::scene::Stamp;
use crate::{Camera, Error, Scene, fail};
#[cfg(not(target_arch = "wasm32"))]
use crate::{Film, Picture};

/// A picture being built up by the reference renderer.
struct Refining {
    tracer: Tracer,
    scene: Option<(Stamp, TraceScene)>,
    picture: Option<(Stamp, View, Accumulation)>,
}

/// Makes pictures of scenes. Opening one takes a moment; keep it.
pub struct Renderer {
    pub(crate) gpu: Gpu,
    preview: Preview,
    uploaded: Option<(Stamp, SceneGpu)>,
    refining: Option<Refining>,
    /// The caller's own show LUT, and whose is in use: 0 for that one, or a
    /// film's number.
    lut: Option<Lut>,
    lut_of: u64,
}

impl Renderer {
    /// A renderer for pictures in memory.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open() -> Result<Self, Error> {
        let gpu =
            pollster::block_on(Gpu::new(&corrode_core::gpu::instance(None), None)).map_err(fail)?;
        Ok(Self::on(gpu, corrode_core::render::PICTURE_FORMAT))
    }

    /// A renderer on a graphics device you have, for textures of a format.
    pub fn on(gpu: Gpu, format: wgpu::TextureFormat) -> Self {
        Self {
            preview: Preview::new(&gpu, format),
            gpu,
            uploaded: None,
            refining: None,
            lut: None,
            lut_of: 0,
        }
    }

    /// The name of the graphics device in use.
    pub fn device(&self) -> String {
        self.gpu.summary().name
    }

    /// Put pictures of scenes through a show LUT from here on, or stop.
    /// Films bring their own.
    pub fn set_lut(&mut self, lut: Option<Lut>) {
        self.lut = lut;
        self.lut_of = 0;
        self.preview.set_lut(self.lut.as_ref());
    }

    /// Go over to a film's show LUT, or back to the caller's.
    pub(crate) fn use_lut(&mut self, film: Option<(u64, Option<&Lut>)>) {
        let (number, lut) = film.unwrap_or((0, self.lut.as_ref()));
        if self.lut_of != number {
            self.preview.set_lut(lut);
            self.lut_of = number;
        }
    }

    /// Draw a scene into a texture of yours, such as a window's, with the
    /// preview renderer.
    pub fn draw(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        settings: &RenderSettings,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) {
        self.use_lut(None);
        let view = camera.view(f64::from(width) / f64::from(height.max(1)));
        let scene = (scene.raw(), scene.stamp());
        self.draw_to(scene, &view, settings, target, (width, height));
    }

    /// Draw into a texture with the preview renderer.
    pub(crate) fn draw_to(
        &mut self,
        (scene, stamp): (&RawScene, Stamp),
        view: &View,
        settings: &RenderSettings,
        target: &wgpu::TextureView,
        (width, height): (u32, u32),
    ) {
        self.ready(scene, stamp);
        let (_, uploaded) = self.uploaded.as_ref().expect("just made ready");
        self.preview
            .render(uploaded, view, settings, target, width, height);
    }

    /// Have the graphics device hold the scene as it now is, sending no
    /// more than has changed.
    fn ready(&mut self, scene: &RawScene, stamp: Stamp) {
        if let Some((held, uploaded)) = &mut self.uploaded {
            if *held == stamp {
                return;
            }
            let only_moved = (held.scene, held.shapes) == (stamp.scene, stamp.shapes);
            if only_moved && self.preview.update(uploaded, scene) {
                *held = stamp;
                return;
            }
        }
        self.uploaded = Some((stamp, self.preview.upload(scene)));
    }

    /// Add samples to the reference renderer's picture, starting again if
    /// anything has changed. Returns how many it has.
    pub(crate) fn refine(
        &mut self,
        (scene, stamp): (&RawScene, Stamp),
        view: &View,
        samples: u32,
        (width, height): (u32, u32),
    ) -> Result<u32, Error> {
        if !Tracer::supported(&self.gpu) {
            return Err(Error(
                "this graphics device cannot run the reference renderer".into(),
            ));
        }
        let gpu = &self.gpu;
        let refining = self.refining.get_or_insert_with(|| Refining {
            tracer: Tracer::new(gpu),
            scene: None,
            picture: None,
        });
        if refining
            .scene
            .as_ref()
            .is_none_or(|(held, _)| *held != stamp)
        {
            refining.scene = Some((stamp, refining.tracer.upload(scene).map_err(fail)?));
        }
        let is_same = refining
            .picture
            .as_ref()
            .is_some_and(|(held, seen, picture)| {
                *held == stamp && seen == view && picture.size() == (width, height)
            });
        if !is_same {
            let picture = refining.tracer.begin(width, height).map_err(fail)?;
            refining.picture = Some((stamp, *view, picture));
        }
        let (_, scene) = refining.scene.as_ref().expect("just uploaded");
        let (_, _, picture) = refining.picture.as_mut().expect("just begun");
        // A few at a time, so that no one piece of work takes so long that
        // the system stops it.
        for _ in 0..samples {
            refining
                .tracer
                .advance(picture, scene, view, &TraceSettings::default(), 1);
            #[cfg(not(target_arch = "wasm32"))]
            refining.tracer.finish().map_err(fail)?;
        }
        Ok(picture.samples())
    }

    /// The reference renderer's picture so far.
    fn refined(&self) -> Option<&Accumulation> {
        let (_, _, picture) = self.refining.as_ref()?.picture.as_ref()?;
        Some(picture)
    }

    /// Show the reference renderer's picture so far.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn develop_to(&self, settings: &RenderSettings, target: &wgpu::TextureView) {
        if let Some(picture) = self.refined() {
            self.preview.develop(picture.average(), settings, target);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Renderer {
    /// A picture by the preview renderer, which is quick.
    pub fn render(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        settings: &RenderSettings,
        width: u32,
        height: u32,
    ) -> Result<Picture, Error> {
        self.use_lut(None);
        let view = camera.view(f64::from(width) / f64::from(height.max(1)));
        self.picture((scene.raw(), scene.stamp()), &view, settings, width, height)
    }

    /// A picture by the reference renderer, which follows light as it
    /// bounces about. More samples give less grain and take longer.
    pub fn trace(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        settings: &RenderSettings,
        width: u32,
        height: u32,
        samples: u32,
    ) -> Result<Picture, Error> {
        self.use_lut(None);
        let view = camera.view(f64::from(width) / f64::from(height.max(1)));
        self.traced(
            (scene.raw(), scene.stamp()),
            &view,
            settings,
            (width, height),
            samples,
        )
    }

    /// A frame of a shot by the preview renderer, as high as the film's
    /// shape makes it.
    pub fn render_shot(
        &mut self,
        film: &mut Film,
        shot: &str,
        frame: f64,
        width: u32,
    ) -> Result<Picture, Error> {
        let height = (f64::from(width) / film.aspect()).round().max(1.0) as u32;
        self.use_lut(Some(film.lut()));
        let posed = film.pose(shot, frame)?;
        self.picture(
            (posed.scene, posed.stamp),
            &posed.view,
            &posed.settings,
            width,
            height,
        )
    }

    /// A frame of a shot by the reference renderer.
    pub fn trace_shot(
        &mut self,
        film: &mut Film,
        shot: &str,
        frame: f64,
        width: u32,
        samples: u32,
    ) -> Result<Picture, Error> {
        let height = (f64::from(width) / film.aspect()).round().max(1.0) as u32;
        self.use_lut(Some(film.lut()));
        let posed = film.pose(shot, frame)?;
        let scene = (posed.scene, posed.stamp);
        self.traced(
            scene,
            &posed.view,
            &posed.settings,
            (width, height),
            samples,
        )
    }

    fn picture(
        &mut self,
        (scene, stamp): (&RawScene, Stamp),
        view: &View,
        settings: &RenderSettings,
        width: u32,
        height: u32,
    ) -> Result<Picture, Error> {
        self.ready(scene, stamp);
        let (_, uploaded) = self.uploaded.as_ref().expect("just made ready");
        self.preview
            .render_frame(uploaded, view, settings, width, height)
            .map_err(fail)
    }

    fn traced(
        &mut self,
        scene: (&RawScene, Stamp),
        view: &View,
        settings: &RenderSettings,
        (width, height): (u32, u32),
        samples: u32,
    ) -> Result<Picture, Error> {
        // Asked for again, the picture is made again, not added to.
        if let Some(refining) = &mut self.refining {
            refining.picture = None;
        }
        self.refine(scene, view, samples.max(1), (width, height))?;
        let picture = self.refined().expect("just made");
        self.preview
            .develop_frame(picture.average(), settings, width, height)
            .map_err(fail)
    }
}
