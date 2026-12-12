//! The temporal frame (`shaders/taa.slang`): what DLSS and FSR resolve.
//!
//! The scene is drawn into an HDR colour target with a Halton-jittered projection, and a motion
//! pass reprojects every pixel into the previous frame from depth and the two cameras. DLSS
//! ([`crate::DlssUpscaler`]) or FSR 3.1 ([`crate::FsrUpscaler`]) resolve the frame with its
//! history; with the anti-aliasing off, nothing is jittered and the display pass shows the frame
//! as drawn. Forge's own TAA resolve and its RCAS sharpening were removed when FSR replaced them
//! (D-070); the history's clip, the Lanczos-3 resampling and the sharpening are in the git history
//! before that commit.
//!
//! The motion is a compute pass (#161): as a fullscreen draw, on the serial frame
//! (`FORGE_ASYNC=0`), the same draw from the same inputs came out one of two ways from one run to
//! the next.
//!
//! The colour and motion targets are transients of the render graph.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use forge_gpu::{
    ComputePipelineDesc, Device, FrameGraph, ImageAccess, ImageHandle, Pipeline, Result,
    ShaderCompiler, ShaderStage, TransientDesc, vk,
};
use glam::{DMat4, Mat4, Vec2};

use crate::cells::CellPos;

/// Colour format of the offscreen scene target.
pub const HDR_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
/// Format of the motion vectors (UV offsets to the previous frame).
pub const MOTION_FORMAT: vk::Format = vk::Format::R16G16_SFLOAT;
/// Frames before the jitter's cycle starts again at native resolution, and the noise that
/// repeats with it (the soft shadows', the occlusion's). An upscaler wants
/// `JITTER_PHASES × (output / render)²` so every output pixel is covered ([`jitter_phases`]).
/// The positions the jitter visits in those frames at the shown size: [`NativeJitter`].
pub const JITTER_PHASES: u32 = 8;

/// Jitter phases for drawing at `render` and presenting at `output` (NVIDIA's rule for DLSS:
/// eight per output pixel covered by one render pixel).
pub fn jitter_phases(render: vk::Extent2D, output: vk::Extent2D) -> u32 {
    let scale = output.height.max(1) as f32 / render.height.max(1) as f32;
    ((JITTER_PHASES as f32 * scale * scale).round() as u32).max(JITTER_PHASES)
}

/// The `index`-th element of the Halton sequence in `base`, in [0, 1).
pub fn halton(mut index: u32, base: u32) -> f32 {
    let mut fraction = 1.0;
    let mut result = 0.0;
    while index > 0 {
        fraction /= base as f32;
        result += fraction * (index % base) as f32;
        index /= base;
    }
    result
}

/// Sub-pixel jitter of frame `index` in a sequence of `phases`, in pixels (x right, y down),
/// in (−0.5, 0.5).
pub fn jitter(index: u64, phases: u32) -> Vec2 {
    let i = (index % u64::from(phases.max(1))) as u32 + 1;
    Vec2::new(halton(i, 2) - 0.5, halton(i, 3) - 0.5)
}

/// [`NativeJitter::RotatedGrid`]'s four positions, pixels (x right, y down): a rotated grid's,
/// each row and each column of a 4 × 4 grid once, a point and its opposite one after the other.
pub const ROTATED_GRID: [Vec2; 4] = [
    Vec2::new(-0.125, -0.375),
    Vec2::new(0.125, 0.375),
    Vec2::new(0.375, -0.125),
    Vec2::new(-0.375, 0.125),
];

/// The positions the jitter visits where the frame is drawn at its shown size (`r.aa.jitter`,
/// #440, D-116). A still image under DLAA or FSR repeats with the jitter's cycle, and its edges
/// change from frame to frame by how many positions the cycle holds, not by their order: over
/// four, half as many pixels change as over eight, and over sixteen twice as many. An
/// upscaler's longer cycle ([`jitter_phases`]) is Halton's either way: it needs a position for
/// every shown pixel a drawn one covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeJitter {
    /// Halton's first [`JITTER_PHASES`] points (bases 2 and 3): the cycle before D-116.
    Halton,
    /// [`ROTATED_GRID`]'s four, twice a round of the noise that repeats with the jitter (the
    /// soft shadows', the occlusion's), which keeps its [`JITTER_PHASES`] frames. The default
    /// (the owner, 2026-12-12).
    #[default]
    RotatedGrid,
}

/// Sub-pixel jitter of frame `index` in a sequence of `phases`, as [`jitter`], or over
/// [`ROTATED_GRID`] where `native` asks for it and the frame is drawn at its shown size
/// (`phases` is [`JITTER_PHASES`]).
pub fn jitter_of(native: NativeJitter, index: u64, phases: u32) -> Vec2 {
    if native == NativeJitter::RotatedGrid && phases == JITTER_PHASES {
        ROTATED_GRID[(index % ROTATED_GRID.len() as u64) as usize]
    } else {
        jitter(index, phases)
    }
}

/// Shifts a projection so the scene moves by `jitter` pixels (x right, y down) on an image of
/// `extent` pixels.
pub fn jittered_projection(projection: Mat4, jitter: Vec2, extent: vk::Extent2D) -> Mat4 {
    let ndc = glam::Vec3::new(
        2.0 * jitter.x / extent.width.max(1) as f32,
        -2.0 * jitter.y / extent.height.max(1) as f32,
        0.0,
    );
    Mat4::from_translation(ndc) * projection
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MotionPush {
    previous_from_current: [f32; 16],
    jitter: [f32; 2],
    depth: u32,
    width: u32,
    height: u32,
    motion: u32,
}

/// What the current frame draws with, from [`Taa::begin`].
#[derive(Clone, Copy, Debug)]
pub struct TaaFrame {
    /// Projection shifted by this frame's jitter: draw with it.
    pub jittered_projection: Mat4,
    /// This frame's jitter in pixels.
    pub jitter: Vec2,
    /// The HDR colour target to draw into (a transient of the frame).
    pub color: ImageHandle,
    /// Size of the targets.
    pub extent: vk::Extent2D,
    /// The previous frame's unjittered clip coordinates from this frame's.
    pub previous_from_current: Mat4,
    /// Nothing on screen matches the frames before (first frame, a cut, a new size).
    pub reset: bool,
}

/// The temporal frame: the jitter, the reprojection and the motion vectors pass.
pub struct Taa {
    pipeline_motion: Pipeline,
    extent: vk::Extent2D,
    frame_index: u64,
    previous_view_proj: Option<DMat4>,
    /// Where the camera stood for `previous_view_proj` (issue #93).
    previous_camera: Option<CellPos>,
    reset: bool,
    /// When false (the anti-aliasing off), frames are drawn without jitter.
    pub enabled: bool,
    /// How much of the shown image is bloom, for the display pass (0.04 by default).
    pub bloom_strength: f32,
    /// Length of the jitter sequence ([`JITTER_PHASES`] at native resolution, more when an
    /// upscaler draws below it: [`jitter_phases`]).
    pub jitter_phases: u32,
    /// The positions the jitter visits at the shown size (`r.aa.jitter`).
    pub native_jitter: NativeJitter,
}

impl Taa {
    /// Compiles the motion pass for frames of `extent`.
    pub fn new(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        extent: vk::Extent2D,
    ) -> Result<Self> {
        let module = device.create_shader_module(
            &shaders.compile("taa.slang", "motion_main", ShaderStage::Compute)?,
            "taa motion",
        )?;
        let pipeline_motion = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (module, "motion_main"),
            push_constant_bytes: std::mem::size_of::<MotionPush>() as u32,
            name: "taa motion",
        });
        device.destroy_shader_module(module);
        Ok(Self {
            pipeline_motion: pipeline_motion?,
            extent,
            frame_index: 0,
            previous_view_proj: None,
            previous_camera: None,
            reset: true,
            enabled: true,
            bloom_strength: 0.04,
            jitter_phases: JITTER_PHASES,
            native_jitter: NativeJitter::default(),
        })
    }

    /// Follows a new size: the frames after it start a new history.
    pub fn resize(&mut self, extent: vk::Extent2D) -> Result<()> {
        self.extent = extent;
        self.reset = true;
        Ok(())
    }

    /// The HDR scene target's format.
    pub fn color_format(&self) -> vk::Format {
        HDR_FORMAT
    }

    /// Discards the history at the next frame (a cut).
    pub fn reset_history(&mut self) {
        self.reset = true;
    }

    /// Frames begun so far (the jitter phase is derived from it).
    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    /// The unjittered world-to-clip of the previous frame, if any.
    pub fn previous_view_proj(&self) -> Option<DMat4> {
        self.previous_view_proj
    }

    /// Starts a frame: declares the HDR colour target and returns the jittered projection to
    /// draw with. `view_proj` is the *unjittered* camera-relative-to-clip of this frame and
    /// `camera` where the camera stands (the reprojection into the previous frame is derived
    /// from them and the previous frame's: the previous clip of a point is its clip in the
    /// previous camera's frame, which sits `camera − previous camera` away, issue #93).
    pub fn begin<'f>(
        &mut self,
        graph: &mut FrameGraph<'f>,
        projection: Mat4,
        view_proj: Mat4,
        camera: CellPos,
    ) -> TaaFrame {
        let jitter = if self.enabled {
            jitter_of(self.native_jitter, self.frame_index, self.jitter_phases)
        } else {
            Vec2::ZERO
        };
        let extent = self.extent;
        let current = view_proj.as_dmat4();
        // A point `x` relative to this camera was `x + (camera − previous camera)` relative to
        // the previous one; the step is small and exact in the cells' arithmetic.
        let previous_from_current = match (self.previous_view_proj, self.previous_camera) {
            (Some(previous), Some(previous_camera)) if !self.reset => {
                let step = camera.relative_to(previous_camera).as_dvec3();
                previous * DMat4::from_translation(step) * current.inverse()
            }
            _ => DMat4::IDENTITY,
        };
        self.previous_camera = Some(camera);
        let reset = self.reset;
        self.previous_view_proj = Some(current);
        self.reset = false;
        self.frame_index += 1;
        let color = graph.transient(TransientDesc {
            name: "taa scene color",
            width: extent.width,
            height: extent.height,
            format: HDR_FORMAT,
            // Written by the visibility resolve (storage) and the sky (attachment), sampled
            // by the upscalers and the display pass; shown as it is without anti-aliasing,
            // where `--capture-linear` copies it out (#423).
            usage: vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::STORAGE
                | vk::ImageUsageFlags::TRANSFER_SRC,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        });
        TaaFrame {
            jittered_projection: jittered_projection(projection, jitter, extent),
            jitter,
            color,
            extent,
            previous_from_current: previous_from_current.as_mat4(),
            reset,
        }
    }

    /// Declares the pass "temporal/motion vectors": for every pixel of the frame drawn with
    /// `depth` (the depth buffer the scene was drawn with), the offset in UV to where it was in
    /// the previous frame, without jitter (the camera's motion; the movers add theirs, #79).
    /// DLSS and FSR read it.
    pub fn motion_vectors<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        frame: &TaaFrame,
        depth: ImageHandle,
    ) -> ImageHandle {
        use vk::PipelineStageFlags2 as S;
        let frame = *frame;
        let extent = frame.extent;
        let motion = graph.transient(TransientDesc {
            name: "taa motion",
            width: extent.width,
            height: extent.height,
            format: MOTION_FORMAT,
            // Storage: written by a compute pass (#161), the movers' motion over the camera's (#79);
            // an attachment of the impostors' draw (D-075 step 4), their pixels' own.
            usage: vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::STORAGE
                | vk::ImageUsageFlags::COLOR_ATTACHMENT,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        });
        let pipeline_motion = &self.pipeline_motion;
        graph
            .pass("temporal/motion vectors")
            .image(depth, ImageAccess::Sampled(S::COMPUTE_SHADER))
            .image(motion, ImageAccess::StorageWrite(S::COMPUTE_SHADER))
            .run(move |resources, commands| {
                commands.bind_pipeline(pipeline_motion);
                commands.push_constants(
                    pipeline_motion,
                    &MotionPush {
                        previous_from_current: frame.previous_from_current.to_cols_array(),
                        jitter: frame.jitter.to_array(),
                        depth: resources.sampled(depth).0,
                        width: extent.width,
                        height: extent.height,
                        motion: resources.storage(motion, 0).0,
                    },
                );
                commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
                Ok(())
            });
        motion
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jitter_covers_the_pixel_evenly() {
        assert_eq!(halton(1, 2), 0.5);
        assert_eq!(halton(2, 2), 0.25);
        let points: Vec<Vec2> = (0..u64::from(JITTER_PHASES))
            .map(|i| jitter(i, JITTER_PHASES))
            .collect();
        let mean = points.iter().copied().sum::<Vec2>() / JITTER_PHASES as f32;
        assert!(mean.length() < 0.08, "{mean}");
        assert!(points.iter().all(|p| p.x.abs() < 0.5 && p.y.abs() < 0.5));
        assert_eq!(
            jitter(u64::from(JITTER_PHASES), JITTER_PHASES),
            jitter(0, JITTER_PHASES)
        );
        let native = vk::Extent2D {
            width: 1600,
            height: 900,
        };
        let half = vk::Extent2D {
            width: 800,
            height: 450,
        };
        assert_eq!(jitter_phases(native, native), JITTER_PHASES);
        assert_eq!(jitter_phases(half, native), 32);
    }

    #[test]
    fn the_rotated_grid_s_jitter_is_centred_and_only_at_the_shown_size() {
        let mean = ROTATED_GRID.iter().copied().sum::<Vec2>();
        assert_eq!(mean, Vec2::ZERO);
        // Each row and each column of a 4 x 4 grid once, and opposite points in turn.
        for axis in 0..2 {
            let mut cells: Vec<i32> = ROTATED_GRID
                .iter()
                .map(|p| ((p[axis] + 0.5) * 4.0).floor() as i32)
                .collect();
            cells.sort_unstable();
            assert_eq!(cells, [0, 1, 2, 3]);
        }
        assert_eq!(ROTATED_GRID[1], -ROTATED_GRID[0]);
        assert_eq!(ROTATED_GRID[3], -ROTATED_GRID[2]);
        // A whole number of rounds in the noise's cycle, which repeats with `jitter_phases`.
        assert_eq!(JITTER_PHASES as usize % ROTATED_GRID.len(), 0);
        let grid = NativeJitter::RotatedGrid;
        assert_eq!(NativeJitter::default(), grid);
        for i in 0..16 {
            assert_eq!(
                jitter_of(grid, i, JITTER_PHASES),
                ROTATED_GRID[(i % 4) as usize]
            );
            // An upscaler's cycle, and the default, are Halton's.
            assert_eq!(jitter_of(grid, i, 32), jitter(i, 32));
            assert_eq!(
                jitter_of(NativeJitter::Halton, i, JITTER_PHASES),
                jitter(i, JITTER_PHASES)
            );
        }
    }

    #[test]
    fn a_jittered_projection_moves_the_scene_by_the_jitter() {
        let projection =
            glam::camera::rh::proj::directx::perspective_infinite_reverse(1.0, 1.5, 0.05);
        let extent = vk::Extent2D {
            width: 300,
            height: 200,
        };
        let shifted = jittered_projection(projection, Vec2::new(0.25, -0.5), extent);
        let point = glam::Vec4::new(3.0, -2.0, -40.0, 1.0);
        let to_pixels = |clip: glam::Vec4| {
            let ndc = clip.truncate() / clip.w;
            Vec2::new((ndc.x * 0.5 + 0.5) * 300.0, (0.5 - ndc.y * 0.5) * 200.0)
        };
        let moved = to_pixels(shifted * point) - to_pixels(projection * point);
        assert!(moved.abs_diff_eq(Vec2::new(0.25, -0.5), 1e-3), "{moved}");
    }

    /// A GPU test (`FORGE_GPU_TESTS=1`): the motion pass's convention, which the upscalers
    /// depend on and which images that repeat to the bit cannot prove. The previous frame's
    /// camera is this frame's panned by a quarter of the clip width and zoomed in twice, so
    /// every pixel's motion is known: the offset in UV from the pixel to where it was, y down,
    /// the jitter taken out, and the sign would flip on any mistake in the matrix, the UV
    /// mapping or the jitter.
    #[test]
    fn the_motion_pass_reports_a_pan_and_a_zoom_in_uv() {
        let Some(mut gpu) = forge_gpu::Headless::for_test(forge_gpu::headless::shaders_of(env!(
            "CARGO_MANIFEST_DIR"
        ))) else {
            return;
        };
        let extent = vk::Extent2D {
            width: 64,
            height: 48,
        };
        let (w, h) = (extent.width, extent.height);
        let mut taa = Taa::new(&gpu.device, &gpu.shaders, extent).expect("the motion pass");
        // The depth the frame was drawn with, a constant: the pass reads the red channel.
        let depth = gpu
            .upload_image(
                "depth",
                w,
                h,
                vk::Format::R32_SFLOAT,
                bytemuck::cast_slice(&vec![0.5_f32; (w * h) as usize]),
            )
            .expect("depth");
        let readback = gpu
            .readback_buffer("motion", u64::from(w * h) * 4)
            .expect("readback");
        // A translation and a scale of clip space: `w` stays 1, so the expectation is exact.
        let previous = Mat4::from_translation(glam::Vec3::new(0.25, 0.0, 0.0))
            * Mat4::from_scale(glam::Vec3::new(2.0, 2.0, 1.0));
        let camera = CellPos::ORIGIN;
        gpu.frame(extent, |graph, _| {
            taa.begin(graph, Mat4::IDENTITY, previous, camera);
        })
        .expect("frame 1");
        let (frame, _) = gpu
            .frame(extent, |graph, _| {
                let frame = taa.begin(graph, Mat4::IDENTITY, Mat4::IDENTITY, camera);
                let depth = graph.import(&depth);
                let motion = taa.motion_vectors(graph, &frame, depth);
                forge_gpu::readback_image(graph, motion, extent, &readback);
                frame
            })
            .expect("frame 2");
        gpu.finish()
            .expect("the frames completed with no validation error");
        assert!(!frame.reset, "the second frame has a history");
        let mut texels = vec![0_u16; (w * h * 2) as usize];
        readback.read(0, &mut texels);
        let jitter = frame.jitter;
        let mut worst = 0.0_f32;
        for y in 0..h {
            for x in 0..w {
                // The pixel's unjittered UV, where it was under the previous camera, and the
                // offset between them; UV's y runs down, clip's y up.
                let uv = Vec2::new(
                    (x as f32 + 0.5 - jitter.x) / w as f32,
                    (y as f32 + 0.5 - jitter.y) / h as f32,
                );
                let ndc = glam::Vec4::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.5, 1.0);
                let p = previous * ndc;
                let was = Vec2::new(p.x / p.w * 0.5 + 0.5, 0.5 - p.y / p.w * 0.5);
                let expected = was - uv;
                let i = ((y * w + x) * 2) as usize;
                let got = Vec2::new(
                    forge_gpu::f16_to_f32(texels[i]),
                    forge_gpu::f16_to_f32(texels[i + 1]),
                );
                worst = worst.max((got - expected).abs().max_element());
            }
        }
        // Halves carry three decimals under 1: the pan alone is 0.125 UV, exact.
        assert!(
            worst < 2e-3,
            "the motion differs from the cameras' by up to {worst} UV"
        );
    }
}
