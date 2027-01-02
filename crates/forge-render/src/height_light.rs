//! The light the city leaves a surface (D-108, step 6, `shaders/height_light.slang`): with no
//! probes, the open sky's light on a surface, gathered against the heights seen from above
//! ([`crate::shadow_rings::RingCache::heights`], drawn by [`crate::MeshletRenderer`]).
//!
//! Each frame, at half resolution, before the resolve: the view depth; a few directions a pixel
//! marched against the heights; one spatial pass of a fixed radius; one temporal pass. The resolve
//! reads the half-resolution texel nearest in depth to its pixel: the share of the open sky's
//! irradiance the surface takes, and the share of the sky its mirror direction sees.
//!
//! A reflection cube's face takes the same light when it is drawn ([`HeightLight::draw_face`]):
//! more directions a texel and no history, since a face is drawn once.

use std::cell::Cell;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use forge_gpu::{
    Buffer, BufferAccess, BufferDesc, BufferHandle, ComputePipelineDesc, Device, FrameGraph,
    FrameSlot, GraphBuffer, GraphImage, ImageAccess, ImageDesc, ImageHandle, MemoryCategory,
    MemoryLocation, Pipeline, Result, ShaderCompiler, ShaderStage, TransientDesc, vk,
};
use glam::{Mat4, Vec3};

use crate::SkyLight;
use crate::meshlet::SunRings;
use crate::shadow_rings::HEIGHT_LEVELS;

/// The faces a frame may gather for besides the camera's view: the cubes' budget at most.
pub const FACE_VIEWS: usize = 6;
/// Directions a texel of a cube's face marches: it is drawn once, with no history to average them.
const FACE_DIRECTIONS: u32 = 32;
/// Half-resolution pixels between two the camera's view marches in a frame, each way: one pixel
/// in four, which goes round with the frames. The filter spreads them and the history holds the
/// rest; every pixel marched each frame cost four times the pass (3.0 ms against 0.8 on an RTX
/// 5060 Laptop GPU at 1600 x 900).
const CAMERA_SPACING: u32 = 2;
/// A view's block in a frame slot's buffer, bytes.
const BLOCK_STRIDE: u64 = 512;
/// The panes' block (#465), after the camera's and the faces'.
const PANE_BLOCK: u64 = 1 + FACE_VIEWS as u64;
/// `PANE_DIRECTIONS` in `height_light.slang`: the block's count is not read by the panes' pass.
const PANE_DIRECTIONS: u32 = 16;

/// Mirrors `Gather` in `height_light.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuGather {
    world_from_clip: [f32; 16],
    previous_from_current: [f32; 16],
    clip_w: [f32; 4],
    offset: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    cloud_frame: [f32; 4],
    heights: u64,
    rings: u64,
    sky: u64,
    directions: u32,
    steps: u32,
    frame: u32,
    reset: u32,
    spacing: u32,
    first: [u32; 2],
    wall_sun: f32,
    panes: GpuPanes,
    /// The frame's lamps (`Lamp` in `meshlet.slang`), or 0: what a blocked direction met is lit
    /// by the street's among them too (D-122).
    lamps: u64,
    /// Their grid by columns (`NearLamps` in `meshlet.slang`), or 0: every lamp is looked at.
    near_lamps: u64,
    /// xyz: where the heights' camera stands in the scene's frame, the lamps'.
    lamp_origin: [f32; 4],
    /// How many lamps.
    lamp_count: u32,
    /// A lux in the resolve's units: one over the frame's reference illuminance.
    lamp_units: f32,
    /// The green and the blue of the colour a blocked direction's light comes back in, its red
    /// one and its luminance one (`bounce_colour`, #480).
    bounce_green: f32,
    bounce_blue: f32,
    /// What the ground and the roofs a blocked direction met reflect of the sun's light (D-126).
    ground_sun: f32,
    pad: f32,
}

/// The green and the blue of the colour a blocked direction's light is sent back in, its red one
/// and its luminance one (`HeightLightSettings::bounce_blue`): both one for a grey, to the bit.
fn bounce_colour(blue: f32) -> (f32, f32) {
    let blue = blue.clamp(0.2, 1.5);
    if blue == 1.0 {
        return (1.0, 1.0);
    }
    ((1.0 - 0.2126 - 0.0722 * blue) / 0.7152, blue)
}

/// The end of `Gather`, which the panes' pass alone reads (#465).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPanes {
    panes: u64,
    pane_rows: u64,
    pane_light: u64,
    pane_origin: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<GpuGather>() as u64 <= BLOCK_STRIDE);

/// Mirrors `Push` in `height_light.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Push {
    gather: u64,
    depth_image: u32,
    z_image: u32,
    last_z_image: u32,
    input_image: u32,
    last_image: u32,
    output_image: u32,
    width: u32,
    height: u32,
    last_count_image: u32,
    count_image: u32,
    cloud_shadow: u32,
    pad: u32,
}

/// The heights seen from above as a pass reads them (`heights.slang`): the levels' `HeightSet`
/// record and their images, which the pass declares sampled.
#[derive(Clone, Copy, Debug)]
pub struct CityHeights {
    /// The `HeightSet` record's device address.
    pub set: u64,
    /// The levels' images this frame drew, finest first.
    pub layers: [ImageHandle; HEIGHT_LEVELS],
    /// The plants' tops (#418), where the set names them.
    pub crowns: Option<ImageHandle>,
    /// The crowns closed (D-123), where the set names them: what a march that sets out from
    /// outside a crown reads of them.
    pub closed: Option<ImageHandle>,
    /// The tiles' highest points and the frame's ceiling (D-123), where the set names them.
    pub tops: Option<BufferHandle>,
    /// The pyramids of highest points (D-124), where the set names them: the two levels', and
    /// the closed crowns'.
    pub pyramids: Option<([ImageHandle; HEIGHT_LEVELS], ImageHandle)>,
}

/// What [`HeightLight::prepare`] makes ready in a frame (D-123), from what the frame drew of the
/// levels.
pub struct HeightPrepare {
    /// The `HeightSet` record's device address.
    pub set: u64,
    /// The levels' images, finest first.
    pub layers: [ImageHandle; HEIGHT_LEVELS],
    /// The plants' tops, and their undersides drawn from below.
    pub crowns: Option<ImageHandle>,
    /// The plants' undersides.
    pub undersides: Option<ImageHandle>,
    /// The closed crowns, written.
    pub closed: Option<ImageHandle>,
    /// The rectangles of them to close again: the middle of each one's first texel relative to
    /// the heights' camera (x, z), and its texels along x and z.
    pub close: Vec<([f32; 2], [u32; 2])>,
    /// The tiles' highest points and the frame's ceiling, written.
    pub tops: Option<BufferHandle>,
    /// The tiles drawn this frame: the level (the heights' by their index, then the crowns) and
    /// its slots.
    pub drawn: Vec<(u32, crate::shadow_rings::SlotRect)>,
    /// The pyramids of highest points (D-124), written: the two levels', and the closed crowns'.
    pub pyramids: Option<([ImageHandle; HEIGHT_LEVELS], ImageHandle)>,
    /// Every tile's pyramids are to be made, not the drawn tiles' alone: they are new.
    pub pyramid_all: bool,
    /// The slots whose closed crowns' pyramid is to be made again, a bit a slot (row by row):
    /// where the crowns were closed again this frame, and a tile round that.
    pub crown_tiles: u64,
}

/// Mirrors `Push` in `height_prepare.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PreparePush {
    set: u64,
    origin: [f32; 2],
    size: [u32; 2],
    output_image: u32,
    level: u32,
    slot: [u32; 2],
    tiles: [u32; 2],
}

/// What a frame's pass needs of the camera's view.
#[derive(Clone, Copy, Debug)]
pub struct HeightLightView {
    /// The view-projection the depth was drawn with, camera-relative (jitter included).
    pub view_proj: Mat4,
    /// From this frame's clip space to the last's.
    pub previous_from_current: Mat4,
    /// A counter for the noise.
    pub frame: u32,
    /// There is no history to read.
    pub reset: bool,
    /// Where the camera stands in the scene's frame (the clouds' shadow, #422).
    pub camera: Vec3,
    /// The frame's lamps ([`crate::MeshletScene::height_lamps`]), whose light on what a blocked
    /// direction met comes back with the sun's (D-122); `None`: none.
    pub lamps: Option<HeightLamps>,
}

/// The frame's lamps as the heights' passes read them (D-122): by night, with no probes, a
/// surface took the lamps' light only straight from a lamp, and the walls no lamp lights stood
/// three to seven times darker than a path tracer's. What a direction of the march meets (the
/// paving, a front) is lit by the street's lamps, unshadowed, and sends that light back as it
/// sends the sun's: most of the lamps' first bounce.
#[derive(Clone, Copy, Debug)]
pub struct HeightLamps {
    /// The frame's lamps' buffer (`Lamp` in `meshlet.slang`).
    pub lamps: u64,
    /// How many.
    pub count: u32,
    /// Their grid by columns (`NearLamps` in `meshlet.slang`, #386), or 0 where the frame has
    /// none: every lamp is looked at for each blocked direction.
    pub near: u64,
}

/// What a view's passes read besides its depth.
#[derive(Clone, Copy, Debug)]
pub struct HeightLightScene {
    /// The heights.
    pub heights: CityHeights,
    /// The sun's rings, for a blocked direction's sun; `None`: unshadowed.
    pub rings: Option<SunRings>,
    /// The sky's light.
    pub sky: SkyLight,
    /// Towards the key light.
    pub sun_dir: Vec3,
    /// Its colour, as the resolve's.
    pub sun_color: Vec3,
    /// From the view's camera to the one the heights and the rings were drawn for.
    pub offset: Vec3,
    /// The clouds' shadow on the sun's light ([`crate::Clouds::shadow`]): what a direction meets
    /// is lit by the sun under it, as the pixels are (#422). `None`: none.
    pub clouds: Option<crate::CloudShadow>,
    /// Where the camera the heights and the rings were drawn for stands, in the scene's frame:
    /// the clouds' shadow map is laid over the scene's ground.
    pub camera: Vec3,
    /// The frame's lamps (D-122); `None`: a blocked direction brings the sun's and the sky's
    /// light alone (a cube's face, or `r.gi.heights_lamps` off).
    pub lamps: Option<HeightLamps>,
    /// A lux in the resolve's units: one over the frame's reference illuminance.
    pub lamp_units: f32,
}

/// A glass's panes as the panes' pass reads and writes them (#465, [`crate::Glass::pane_light`]).
#[derive(Clone, Copy)]
pub struct PaneLightSource<'f> {
    /// Each pane's middle and its outward normal as given: two `float4` a pane.
    pub places: u64,
    /// Each pane's transform this frame: three rows of a 3 x 4 matrix, all zero for a hidden one.
    pub rows: u64,
    /// Each pane's share of the open sky's irradiance and the frames it is the mean of: a
    /// `float4` a pane, which the pass averages into.
    pub light: &'f GraphBuffer,
    /// How many panes.
    pub count: u32,
}

/// The settings (`r.gi.heights_*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightLightSettings {
    /// How far a direction is marched, metres.
    pub reach: f32,
    /// What a blocked direction's face is taken to reflect: a guess, a city's albedo by default
    /// (the sky's own ground is 0.3, which measured a quarter of a stop bright in the city). A
    /// scene of lighter walls gives its own (`Look::height_reflectance`: the village's 0.3, #418).
    pub reflectance: f32,
    /// What a wall a blocked direction met reflects of the sun's light (#474,
    /// `Look::height_wall_reflectance`): `reflectance` also stands for how little of the sky a
    /// face sees, and a sunlit front, whose sun comes from the rings, sent a third of a path
    /// tracer's light into a garden's shade. The same as `reflectance` by default; the
    /// village's plaster, 0.7.
    pub wall_reflectance: f32,
    /// What the ground and the roofs a blocked direction met reflect of the sun's light (D-126,
    /// #493, `Look::height_ground_reflectance`). `reflectance` stood for two things there: what
    /// the ground sends back, and how little of the sky it sees; raised for the first, it
    /// lifted the sky's part with it and the low sun went over. The sky's light on any face
    /// keeps `reflectance`. The same as `reflectance` by default; the village's 0.45, between
    /// its paving's 0.58 and its lawn's 0.27.
    pub ground_reflectance: f32,
    /// Directions a marched pixel takes each frame (the camera's view marches one pixel in four).
    pub directions: u32,
    /// Steps a direction takes.
    pub steps: u32,
    /// The street cubes' ambient light over the gathered light where they stand, else left out
    /// (a room's cube stays its room's light either way).
    pub street_cubes: bool,
    /// Whether the light keeps its amount and takes the street cubes' colour where one stands
    /// (`r.gi.heights_cube_colour`, #420): a blocked direction's guessed reflectance is grey, and
    /// the shade came out the sky's blue.
    pub cube_colour: bool,
    /// With `cube_colour`: whether the cubes' colour is laid on (`r.gi.heights_cube_tint`). Off,
    /// the light keeps its own colour (#480): a street cube stands where the camera has been, and
    /// a white house front reached across a lawn took the lawn's green from a cube 28 m back. A
    /// look that gives the bounce its colour (`bounce_blue`) turns it off.
    pub cube_tint: bool,
    /// The blue of what a blocked direction sends back, against a grey's of the same luminance
    /// (`r.gi.heights_bounce_blue`, `Look::height_bounce_blue`, #480): 1, grey. Plaster, lawns
    /// and paving send back less blue than red; with a grey bounce a house front in shade read
    /// 26 % over a path tracer's blue.
    pub bounce_blue: f32,
    /// Whether a plant's own leaves and bark take this light, read as their crown's
    /// (`r.gi.heights_plants`, #462). Off, they take the open sky's whole amount, as #418 left
    /// them: under a crown, six times a path tracer's.
    pub plants: bool,
    /// Whether the glass's panes take it on their cloths (`r.gi.heights_panes`, #465): each
    /// pane's share gathered at its middle, which the glass pass reads. Off, a pane's cloths
    /// take the open sky's whole amount, more than the wall they hang in.
    pub panes: bool,
    /// Whether what a blocked direction met is lit by the street's lamps too
    /// (`r.gi.heights_lamps`, D-122): most of the lamps' first bounce by night. Off, a wall no
    /// lamp lights keeps the night sky's light alone.
    pub lamps: bool,
    /// Whether a march goes through the plants' crowns as half open (`r.gi.heights_crowns`,
    /// #418): a plant stands in no column of the heights, and the lawn under a tree had the whole
    /// sky. Off, the plants' tops are not drawn.
    pub crowns: bool,
    /// What a crown stops of the light through it: an extinction, per metre. Fitted with
    /// `crown_clear` on the village's garden under the sky alone (the sun at the horizon), where
    /// a path tracer's lawn keeps 26 to 36 % of what it has with no plant round it.
    pub crown_density: f32,
    /// The share of a plant's height past a shrub's (1.5 m, leaves to the ground) that stands
    /// clear under its crown: a guess, the plants' tops hold no underside.
    pub crown_clear: f32,
    /// The share of the sun's light on a crown that leaves it towards what stands under or beside
    /// it, and a third of that of the open sky's: a path's leaves seen from under a crown are
    /// 1 150 to 1 300 cd/m² by day where the lawn in the open sun is 5 400 to 10 900.
    pub crown_through: f32,
    /// What a closed crown stops of the light through it, per metre, for a march that sets out
    /// from outside it (#474): twice `crown_density`. At that density a thin crown let twice a
    /// path tracer's sky through to the lawn and the wall under it, which showed at a low sun.
    pub closed_density: f32,
    /// Whether a march that sets out from outside every crown meets the crowns as they are drawn
    /// (`r.gi.heights_undersides`, D-123): between their top and their underside, the plants
    /// drawn from below, their holes filled, and dark for what they stop. A plant's own leaves
    /// keep the three numbers above, which #462 fitted their light on. Off, those numbers are
    /// every march's: in a wood the shade was 1.7 times a path tracer's.
    pub undersides: bool,
    /// Whether a march that sets out from outside every crown walks down pyramids of highest
    /// points and cannot miss what stands in its way (`r.gi.heights_walk`, D-124). Off, it takes
    /// its steps, and past 60 m one sample of a step misses a house: near buildings and trees
    /// the sky came in at 1.2 to 1.4 times a path tracer's.
    pub walk: bool,
    /// Whether a march ends where it stands over everything and gives the steps that saves to
    /// the low directions (`r.gi.heights_spread`, D-123): `steps` is then what a direction that
    /// goes the whole reach takes. Off, every direction takes `steps`.
    pub spread: bool,
}

impl Default for HeightLightSettings {
    fn default() -> Self {
        Self {
            reach: 256.0,
            reflectance: 0.15,
            wall_reflectance: 0.15,
            ground_reflectance: 0.15,
            directions: 4,
            // 12 grew by 1.68 a step, and past 30 m one sample of a step missed a house or a
            // crown: at a low sun the bright sky near the horizon came in (D-123).
            steps: 24,
            street_cubes: false,
            cube_colour: true,
            cube_tint: true,
            bounce_blue: 1.0,
            plants: true,
            panes: true,
            lamps: true,
            crowns: true,
            crown_density: 0.7,
            crown_clear: 0.4,
            crown_through: 0.085,
            closed_density: 1.4,
            undersides: true,
            walk: true,
            spread: true,
        }
    }
}

/// What a view's passes give the resolve: the gathered light and the view depth it is picked by,
/// both at half the view's resolution.
#[derive(Clone, Copy, Debug)]
pub struct HeightLightImages {
    /// rgb: the share of the open sky's irradiance the surface takes; a: the share of the sky its
    /// mirror direction sees.
    pub light: ImageHandle,
    /// The view depth of each texel.
    pub z: ImageHandle,
}

/// The passes and the images that outlive a frame.
pub struct HeightLight {
    z: Pipeline,
    trace: Pipeline,
    filter: Pipeline,
    temporal: Pipeline,
    panes: Pipeline,
    /// What makes the levels ready (D-123, `height_prepare.slang`): the crowns closed, a tile's
    /// highest point, the frame's ceiling.
    close: Pipeline,
    tile_tops: Pipeline,
    ceiling: Pipeline,
    /// The pyramids of highest points (D-124): the levels', the closed crowns'.
    pyramid: Pipeline,
    crown_pyramid: Pipeline,
    /// The camera's light of the frames before, written in turn, and their view depths.
    history: [GraphImage; 2],
    depths: [GraphImage; 2],
    /// How many frames each pixel of `history` is the average of.
    counts: [GraphImage; 2],
    /// A cube's face's light and view depth, at half the face, and its light before the filter:
    /// no transient, so that a frame's are laid out the same however many faces it draws.
    face_light: GraphImage,
    face_z: GraphImage,
    face_raw: GraphImage,
    /// Per frame slot, the views' blocks: the camera's, then the faces'.
    blocks: Vec<Buffer>,
    /// Which of `history` the last frame wrote.
    turn: Cell<usize>,
    /// The renderer's frame the camera's passes last ran in: any other than the one before this
    /// one, and its images hold nothing of the frame before.
    last_frame: Cell<Option<u64>>,
    extent: vk::Extent2D,
    face: u32,
}

fn half(extent: vk::Extent2D) -> vk::Extent2D {
    vk::Extent2D {
        width: (extent.width / 2).max(1),
        height: (extent.height / 2).max(1),
    }
}

impl HeightLight {
    /// Makes the passes and images for a frame of `extent` and cube faces `face` texels a side.
    pub fn new(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        extent: vk::Extent2D,
        face: u32,
    ) -> Result<Self> {
        let make = |entry: &'static str, name: &'static str| -> Result<Pipeline> {
            let module = device.create_shader_module(
                &shaders.compile("height_light.slang", entry, ShaderStage::Compute)?,
                name,
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: std::mem::size_of::<Push>() as u32,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let prepare = |entry: &'static str, name: &'static str| -> Result<Pipeline> {
            let module = device.create_shader_module(
                &shaders.compile("height_prepare.slang", entry, ShaderStage::Compute)?,
                name,
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: std::mem::size_of::<PreparePush>() as u32,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let image = |size: vk::Extent2D, format: vk::Format, name: &'static str| {
            GraphImage::new(
                device,
                ImageDesc {
                    width: size.width,
                    height: size.height,
                    format,
                    usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
                    aspect: vk::ImageAspectFlags::COLOR,
                    mip_levels: 1,
                    name,
                },
            )
        };
        let size = half(extent);
        let face_size = half(vk::Extent2D {
            width: face,
            height: face,
        });
        let (light, depth) = (vk::Format::R16G16B16A16_SFLOAT, vk::Format::R32_SFLOAT);
        let blocks = (0..forge_gpu::FRAMES_IN_FLIGHT)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: (PANE_BLOCK + 1) * BLOCK_STRIDE,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("height light views {i}"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            z: make("z_main", "height light depth")?,
            trace: make("trace_main", "height light")?,
            filter: make("filter_main", "height light filter")?,
            temporal: make("temporal_main", "height light history")?,
            panes: make("panes_main", "height light of the panes")?,
            close: prepare("close_main", "crowns closed")?,
            tile_tops: prepare("tops_main", "heights' tiles' tops")?,
            ceiling: prepare("ceiling_main", "heights' ceiling")?,
            pyramid: prepare("pyramid_main", "heights' pyramids")?,
            crown_pyramid: prepare("crown_pyramid_main", "crowns' pyramid")?,
            history: [
                image(size, light, "height light history 0")?,
                image(size, light, "height light history 1")?,
            ],
            depths: [
                image(size, depth, "height light depth 0")?,
                image(size, depth, "height light depth 1")?,
            ],
            counts: [
                image(size, vk::Format::R16G16_SFLOAT, "height light frames 0")?,
                image(size, vk::Format::R16G16_SFLOAT, "height light frames 1")?,
            ],
            face_light: image(face_size, light, "height light of a face")?,
            face_z: image(face_size, depth, "height light depth of a face")?,
            face_raw: image(face_size, light, "height light of a face, raw")?,
            blocks,
            turn: Cell::new(0),
            last_frame: Cell::new(None),
            extent,
            face,
        })
    }

    /// The frame size it was made for.
    pub fn extent(&self) -> vk::Extent2D {
        self.extent
    }

    /// The sampled indices of the light and the view depth the camera's passes will write this
    /// frame, before [`Self::draw`], which the frame's block names for the resolve. It changes
    /// nothing: a frame's block is built more than once.
    pub fn next_indices(&self) -> [u32; 2] {
        let next = 1 - self.turn.get();
        [
            self.history[next].sampled().0,
            self.depths[next].sampled().0,
        ]
    }

    /// What its images hold is not of the frame before (the rings were off for a while): the next
    /// frame reads no history.
    pub fn invalidate(&self) {
        self.last_frame.set(None);
    }

    /// The sampled indices of a face's light and view depth, for its block.
    pub fn face_indices(&self) -> [u32; 2] {
        [self.face_light.sampled().0, self.face_z.sampled().0]
    }

    #[allow(clippy::too_many_arguments)]
    fn block(
        &self,
        slot: FrameSlot,
        index: u64,
        view_proj: Mat4,
        previous_from_current: Mat4,
        scene: &HeightLightScene,
        settings: HeightLightSettings,
        directions: u32,
        frame: u32,
        reset: bool,
        spacing: u32,
    ) -> u64 {
        let reach = settings.reach.max(1.0);
        let block = GpuGather {
            world_from_clip: view_proj.inverse().to_cols_array(),
            previous_from_current: previous_from_current.to_cols_array(),
            clip_w: view_proj.row(3).to_array(),
            offset: scene.offset.extend(0.0).to_array(),
            sun_dir: scene.sun_dir.normalize_or_zero().extend(reach).to_array(),
            sun_color: scene
                .sun_color
                .extend(settings.reflectance.clamp(0.0, 1.0))
                .to_array(),
            // The map's corner from the heights' camera, and that camera's height: the marches'
            // points are relative to it.
            cloud_frame: scene.clouds.map_or([0.0; 4], |c| {
                [
                    c.frame[0] - scene.camera.x,
                    c.frame[1] - scene.camera.z,
                    c.frame[2],
                    scene.camera.y,
                ]
            }),
            heights: scene.heights.set,
            rings: SunRings::address(scene.rings),
            sky: scene.sky.address,
            directions: directions.clamp(1, 64),
            steps: settings.steps.clamp(2, 64),
            frame,
            reset: u32::from(reset),
            spacing,
            // One in four goes round in four frames; all of them start at the first.
            first: if spacing > 1 {
                [frame & 1, (frame >> 1) & 1]
            } else {
                [0; 2]
            },
            wall_sun: settings.wall_reflectance.clamp(0.0, 1.0),
            panes: GpuPanes::zeroed(),
            lamps: scene.lamps.map_or(0, |l| l.lamps),
            near_lamps: scene.lamps.map_or(0, |l| l.near),
            lamp_origin: scene.camera.extend(0.0).to_array(),
            lamp_count: scene.lamps.map_or(0, |l| l.count),
            lamp_units: scene.lamp_units,
            bounce_green: bounce_colour(settings.bounce_blue).0,
            bounce_blue: bounce_colour(settings.bounce_blue).1,
            ground_sun: settings.ground_reflectance.clamp(0.0, 1.0),
            pad: 0.0,
        };
        let buffer = &self.blocks[slot.index];
        buffer.write(index * BLOCK_STRIDE, &[block]);
        buffer.address() + index * BLOCK_STRIDE
    }

    /// The view depth, then the march: `raw` holds the gathered light of `depth`'s view.
    #[allow(clippy::too_many_arguments)]
    fn gather<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        depth: ImageHandle,
        z: ImageHandle,
        raw: ImageHandle,
        scene: &HeightLightScene,
        block: u64,
        size: vk::Extent2D,
        spacing: u32,
    ) {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let groups = (size.width.div_ceil(8), size.height.div_ceil(8));
        let marched = (
            size.width.div_ceil(spacing).div_ceil(8),
            size.height.div_ceil(spacing).div_ceil(8),
        );
        let base = Push {
            gather: block,
            depth_image: 0,
            z_image: 0,
            last_z_image: 0,
            input_image: 0,
            last_image: 0,
            output_image: 0,
            width: size.width,
            height: size.height,
            last_count_image: 0,
            count_image: 0,
            cloud_shadow: u32::MAX,
            pad: 0,
        };
        let clouds = scene.clouds;
        let (z_pass, trace) = (&self.z, &self.trace);
        graph
            .pass("gi/height depth")
            .image(depth, ImageAccess::Sampled(compute))
            .image(z, ImageAccess::StorageWrite(compute))
            .run(move |resources, commands| {
                commands.bind_pipeline(z_pass);
                commands.push_constants(
                    z_pass,
                    &Push {
                        depth_image: resources.sampled(depth).0,
                        output_image: resources.storage(z, 0).0,
                        ..base
                    },
                );
                commands.dispatch(groups.0, groups.1, 1);
                Ok(())
            });
        let mut builder = graph
            .pass("gi/height trace")
            .image(z, ImageAccess::Sampled(compute))
            .image(raw, ImageAccess::StorageWrite(compute))
            .buffer(scene.sky.buffer, BufferAccess::ShaderRead(compute))
            .image(scene.sky.table, ImageAccess::Sampled(compute));
        for layer in scene
            .heights
            .layers
            .into_iter()
            .chain(scene.heights.crowns)
            .chain(scene.heights.closed)
            .chain(clouds.map(|c| c.image))
        {
            builder = builder.image(layer, ImageAccess::Sampled(compute));
        }
        if let Some(tops) = scene.heights.tops {
            builder = builder.buffer(tops, BufferAccess::ShaderRead(compute));
        }
        if let Some((levels, crowns)) = scene.heights.pyramids {
            for pyramid in levels.into_iter().chain([crowns]) {
                builder = builder.image(pyramid, ImageAccess::Sampled(compute));
            }
        }
        SunRings::declare(scene.rings, builder, compute).run(move |resources, commands| {
            commands.bind_pipeline(trace);
            commands.push_constants(
                trace,
                &Push {
                    z_image: resources.sampled(z).0,
                    output_image: resources.storage(raw, 0).0,
                    cloud_shadow: clouds.map_or(u32::MAX, |c| resources.sampled(c.image).0),
                    ..base
                },
            );
            commands.dispatch(marched.0, marched.1, 1);
            Ok(())
        });
    }

    /// Declares the passes that make the levels ready for the frame's marches (D-123), after the
    /// frame's tiles are drawn: the crowns closed where a tile they are made of was drawn, each
    /// drawn tile's highest point, and the frame's ceiling from them.
    pub fn prepare<'f>(&'f self, graph: &mut FrameGraph<'f>, work: HeightPrepare) {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let base = PreparePush {
            set: work.set,
            origin: [0.0; 2],
            size: [0; 2],
            output_image: 0,
            level: 0,
            slot: [0; 2],
            tiles: [0; 2],
        };
        if let (Some(closed), Some(crowns), Some(undersides), false) = (
            work.closed,
            work.crowns,
            work.undersides,
            work.close.is_empty(),
        ) {
            let (pipeline, close) = (&self.close, work.close);
            let mut builder = graph
                .pass("gi/crown close")
                .image(closed, ImageAccess::StorageReadWrite(compute))
                .image(crowns, ImageAccess::Sampled(compute))
                .image(undersides, ImageAccess::Sampled(compute));
            for layer in work.layers {
                builder = builder.image(layer, ImageAccess::Sampled(compute));
            }
            builder.run(move |resources, commands| {
                commands.bind_pipeline(pipeline);
                let output_image = resources.storage(closed, 0).0;
                for (origin, size) in &close {
                    commands.push_constants(
                        pipeline,
                        &PreparePush {
                            origin: *origin,
                            size: *size,
                            output_image,
                            ..base
                        },
                    );
                    commands.dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
                }
                Ok(())
            });
        }
        // The pyramids of highest points (D-124): a drawn tile's, each level straight from the
        // level's own texels, and the closed crowns' for the tiles closed again.
        if let Some((levels, crown_pyramid)) = work.pyramids {
            use crate::shadow_rings::{PYRAMID_MIPS, RING_TILES, SlotRect, TILE_TEXELS};
            let whole = SlotRect {
                x: 0,
                y: 0,
                w: RING_TILES as u32,
                h: RING_TILES as u32,
            };
            let tiles: Vec<(u32, SlotRect)> = if work.pyramid_all {
                (0..HEIGHT_LEVELS as u32)
                    .map(|level| (level, whole))
                    .collect()
            } else {
                work.drawn
                    .iter()
                    .copied()
                    .filter(|(level, _)| (*level as usize) < HEIGHT_LEVELS)
                    .collect()
            };
            // One thread a pyramid texel: a tile holds this many a side at level `mip`.
            let groups = |rect: SlotRect, mip: u32| {
                let side = TILE_TEXELS >> (mip + 1);
                ((rect.w * side).div_ceil(8), (rect.h * side).div_ceil(8))
            };
            if !tiles.is_empty() {
                let pipeline = &self.pyramid;
                let mut builder = graph.pass("gi/height pyramids");
                for (pyramid, layer) in levels.into_iter().zip(work.layers) {
                    builder = builder
                        .image(pyramid, ImageAccess::StorageWrite(compute))
                        .image(layer, ImageAccess::Sampled(compute));
                }
                builder.run(move |resources, commands| {
                    commands.bind_pipeline(pipeline);
                    for (level, rect) in &tiles {
                        for mip in 0..PYRAMID_MIPS {
                            commands.push_constants(
                                pipeline,
                                &PreparePush {
                                    size: [mip, 0],
                                    output_image: resources.storage(levels[*level as usize], mip).0,
                                    level: *level,
                                    slot: [rect.x, rect.y],
                                    tiles: [rect.w, rect.h],
                                    ..base
                                },
                            );
                            let (x, y) = groups(*rect, mip);
                            commands.dispatch(x, y, 1);
                        }
                    }
                    Ok(())
                });
            }
            // The closed crowns' tiles, row by row: every one where the pyramids are new.
            let crown_slots: Vec<[u32; 2]> = (0..(RING_TILES * RING_TILES) as u32)
                .filter(|slot| work.pyramid_all || work.crown_tiles >> slot & 1 != 0)
                .map(|slot| [slot % RING_TILES as u32, slot / RING_TILES as u32])
                .collect();
            if let (Some(closed), false) = (work.closed, crown_slots.is_empty()) {
                let pipeline = &self.crown_pyramid;
                graph
                    .pass("gi/crown pyramid")
                    .image(crown_pyramid, ImageAccess::StorageWrite(compute))
                    .image(closed, ImageAccess::Sampled(compute))
                    .run(move |resources, commands| {
                        commands.bind_pipeline(pipeline);
                        let one = SlotRect {
                            x: 0,
                            y: 0,
                            w: 1,
                            h: 1,
                        };
                        for slot in &crown_slots {
                            for mip in 0..PYRAMID_MIPS {
                                commands.push_constants(
                                    pipeline,
                                    &PreparePush {
                                        size: [mip, 0],
                                        output_image: resources.storage(crown_pyramid, mip).0,
                                        slot: *slot,
                                        tiles: [1, 1],
                                        ..base
                                    },
                                );
                                let (x, y) = groups(one, mip);
                                commands.dispatch(x, y, 1);
                            }
                        }
                        Ok(())
                    });
            }
        }
        let Some(tops) = work.tops else {
            return;
        };
        if !work.drawn.is_empty() {
            let (pipeline, drawn) = (&self.tile_tops, work.drawn);
            let mut builder = graph
                .pass("gi/height tops")
                .buffer(tops, BufferAccess::ShaderReadWrite(compute));
            for layer in work.layers.into_iter().chain(work.crowns) {
                builder = builder.image(layer, ImageAccess::Sampled(compute));
            }
            builder.run(move |_, commands| {
                commands.bind_pipeline(pipeline);
                for (level, rect) in &drawn {
                    commands.push_constants(
                        pipeline,
                        &PreparePush {
                            level: *level,
                            slot: [rect.x, rect.y],
                            tiles: [rect.w, rect.h],
                            ..base
                        },
                    );
                    commands.dispatch(rect.w, rect.h, 1);
                }
                Ok(())
            });
        }
        let pipeline = &self.ceiling;
        graph
            .pass("gi/height ceiling")
            .buffer(tops, BufferAccess::ShaderReadWrite(compute))
            .run(move |_, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &base);
                commands.dispatch(1, 1, 1);
                Ok(())
            });
    }

    /// Declares the pass that gathers, for each of a glass's panes, the share of the open sky's
    /// irradiance the heights leave its outer face (#465): what the wall round it takes, which
    /// the glass pass then gives its cloths in the open sky's place. `frame` turns the noise;
    /// `scene.camera` is where the heights' camera stands in the panes' frame. Returns the panes'
    /// light as the glass pass declares it read.
    pub fn panes<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        frame: u32,
        scene: &HeightLightScene,
        settings: HeightLightSettings,
        source: PaneLightSource<'f>,
    ) -> BufferHandle {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let block = self.block(
            slot,
            PANE_BLOCK,
            Mat4::IDENTITY,
            Mat4::IDENTITY,
            scene,
            settings,
            PANE_DIRECTIONS,
            frame,
            false,
            1,
        );
        self.blocks[slot.index].write(
            PANE_BLOCK * BLOCK_STRIDE + std::mem::offset_of!(GpuGather, panes) as u64,
            &[GpuPanes {
                panes: source.places,
                pane_rows: source.rows,
                pane_light: source.light.address(),
                pane_origin: scene.camera.extend(0.0).to_array(),
            }],
        );
        let light = graph.import_buffer(source.light);
        let clouds = scene.clouds;
        let count = source.count;
        let pipeline = &self.panes;
        let mut builder = graph
            .pass("gi/height panes")
            .buffer(light, BufferAccess::ShaderReadWrite(compute))
            .buffer(scene.sky.buffer, BufferAccess::ShaderRead(compute))
            .image(scene.sky.table, ImageAccess::Sampled(compute));
        for layer in scene
            .heights
            .layers
            .into_iter()
            .chain(scene.heights.crowns)
            .chain(scene.heights.closed)
            .chain(clouds.map(|c| c.image))
        {
            builder = builder.image(layer, ImageAccess::Sampled(compute));
        }
        if let Some(tops) = scene.heights.tops {
            builder = builder.buffer(tops, BufferAccess::ShaderRead(compute));
        }
        if let Some((levels, crowns)) = scene.heights.pyramids {
            for pyramid in levels.into_iter().chain([crowns]) {
                builder = builder.image(pyramid, ImageAccess::Sampled(compute));
            }
        }
        SunRings::declare(scene.rings, builder, compute).run(move |resources, commands| {
            commands.bind_pipeline(pipeline);
            commands.push_constants(
                pipeline,
                &Push {
                    gather: block,
                    depth_image: 0,
                    z_image: 0,
                    last_z_image: 0,
                    input_image: 0,
                    last_image: 0,
                    output_image: 0,
                    width: count,
                    height: 1,
                    last_count_image: 0,
                    count_image: 0,
                    cloud_shadow: clouds.map_or(u32::MAX, |c| resources.sampled(c.image).0),
                    pad: 0,
                },
            );
            commands.dispatch(count.div_ceil(64), 1, 1);
            Ok(())
        });
        light
    }

    /// The spatial pass: `raw` into `filtered`, by `z`.
    fn filter<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        z: ImageHandle,
        raw: ImageHandle,
        filtered: ImageHandle,
        block: u64,
        size: vk::Extent2D,
    ) {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let filter = &self.filter;
        graph
            .pass("gi/height filter")
            .image(raw, ImageAccess::Sampled(compute))
            .image(z, ImageAccess::Sampled(compute))
            .image(filtered, ImageAccess::StorageWrite(compute))
            .run(move |resources, commands| {
                commands.bind_pipeline(filter);
                commands.push_constants(
                    filter,
                    &Push {
                        gather: block,
                        depth_image: 0,
                        z_image: resources.sampled(z).0,
                        last_z_image: 0,
                        input_image: resources.sampled(raw).0,
                        last_image: 0,
                        output_image: resources.storage(filtered, 0).0,
                        width: size.width,
                        height: size.height,
                        last_count_image: 0,
                        count_image: 0,
                        cloud_shadow: u32::MAX,
                        pad: 0,
                    },
                );
                commands.dispatch(size.width.div_ceil(8), size.height.div_ceil(8), 1);
                Ok(())
            });
    }

    fn transient<'f>(
        graph: &mut FrameGraph<'f>,
        name: &'static str,
        size: vk::Extent2D,
    ) -> ImageHandle {
        graph.transient(TransientDesc {
            name,
            width: size.width,
            height: size.height,
            format: vk::Format::R16G16B16A16_SFLOAT,
            usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        })
    }

    /// Declares the camera's passes over `depth` in the renderer's frame `frame` (a count that
    /// goes up by one a frame), and returns what the resolve reads: the images
    /// [`Self::next_indices`] named before it.
    #[allow(clippy::too_many_arguments)]
    pub fn draw<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        frame: u64,
        depth: ImageHandle,
        view: HeightLightView,
        scene: HeightLightScene,
        settings: HeightLightSettings,
    ) -> HeightLightImages {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let size = half(self.extent);
        let turn = 1 - self.turn.get();
        self.turn.set(turn);
        let before = self.last_frame.replace(Some(frame));
        let reset = view.reset || before.is_none() || before != frame.checked_sub(1);
        let block = self.block(
            slot,
            0,
            view.view_proj,
            view.previous_from_current,
            &scene,
            settings,
            settings.directions,
            view.frame,
            reset,
            CAMERA_SPACING,
        );
        let z = graph.import(&self.depths[turn]);
        let last_z = graph.import(&self.depths[1 - turn]);
        let next = graph.import(&self.history[turn]);
        let last = graph.import(&self.history[1 - turn]);
        let count = graph.import(&self.counts[turn]);
        let last_count = graph.import(&self.counts[1 - turn]);
        let raw = Self::transient(
            graph,
            "height light raw",
            vk::Extent2D {
                width: size.width.div_ceil(CAMERA_SPACING),
                height: size.height.div_ceil(CAMERA_SPACING),
            },
        );
        let filtered = Self::transient(graph, "height light filtered", size);
        self.gather(graph, depth, z, raw, &scene, block, size, CAMERA_SPACING);
        self.filter(graph, z, raw, filtered, block, size);
        let temporal = &self.temporal;
        graph
            .pass("gi/height history")
            .image(filtered, ImageAccess::Sampled(compute))
            .image(z, ImageAccess::Sampled(compute))
            .image(last, ImageAccess::Sampled(compute))
            .image(last_z, ImageAccess::Sampled(compute))
            .image(last_count, ImageAccess::Sampled(compute))
            .image(next, ImageAccess::StorageWrite(compute))
            .image(count, ImageAccess::StorageWrite(compute))
            .run(move |resources, commands| {
                commands.bind_pipeline(temporal);
                commands.push_constants(
                    temporal,
                    &Push {
                        gather: block,
                        depth_image: 0,
                        z_image: resources.sampled(z).0,
                        last_z_image: resources.sampled(last_z).0,
                        input_image: resources.sampled(filtered).0,
                        last_image: resources.sampled(last).0,
                        output_image: resources.storage(next, 0).0,
                        width: size.width,
                        height: size.height,
                        last_count_image: resources.sampled(last_count).0,
                        count_image: resources.storage(count, 0).0,
                        cloud_shadow: u32::MAX,
                        pad: 0,
                    },
                );
                commands.dispatch(size.width.div_ceil(8), size.height.div_ceil(8), 1);
                Ok(())
            });
        HeightLightImages { light: next, z }
    }

    /// Declares the passes of a cube's face over its `depth`, the `index`-th of the frame's
    /// (under [`FACE_VIEWS`]): its light marched for its own texels, with no history.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_face<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        index: usize,
        depth: ImageHandle,
        view_proj: Mat4,
        scene: HeightLightScene,
        settings: HeightLightSettings,
    ) -> HeightLightImages {
        debug_assert!(index < FACE_VIEWS);
        let size = half(vk::Extent2D {
            width: self.face,
            height: self.face,
        });
        let block = self.block(
            slot,
            1 + index as u64,
            view_proj,
            Mat4::IDENTITY,
            &scene,
            settings,
            FACE_DIRECTIONS,
            index as u32,
            true,
            1,
        );
        let z = graph.import(&self.face_z);
        let light = graph.import(&self.face_light);
        let raw = graph.import(&self.face_raw);
        self.gather(graph, depth, z, raw, &scene, block, size, 1);
        self.filter(graph, z, raw, light, block, size);
        HeightLightImages { light, z }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gather_record_holds_the_lamps_where_the_shader_reads_them() {
        // `Gather` in `height_light.slang`: the panes' end, then the lamps' (D-122), a `float4`
        // on sixteen bytes.
        assert_eq!(std::mem::offset_of!(GpuGather, panes), 264);
        assert_eq!(std::mem::offset_of!(GpuGather, lamps), 304);
        assert_eq!(std::mem::offset_of!(GpuGather, near_lamps), 312);
        assert_eq!(std::mem::offset_of!(GpuGather, lamp_origin), 320);
        assert_eq!(std::mem::offset_of!(GpuGather, lamp_count), 336);
        assert_eq!(std::mem::offset_of!(GpuGather, lamp_units), 340);
        // The bounce's colour (#480), two scalars after them.
        assert_eq!(std::mem::offset_of!(GpuGather, bounce_green), 344);
        assert_eq!(std::mem::offset_of!(GpuGather, bounce_blue), 348);
        // The ground's own figure for the sun (D-126), and four bytes to the pointers' eight.
        assert_eq!(std::mem::offset_of!(GpuGather, ground_sun), 352);
        assert_eq!(std::mem::size_of::<GpuGather>(), 360);
        assert!(std::mem::size_of::<GpuGather>() as u64 <= BLOCK_STRIDE);
        // `Push` in `height_prepare.slang`: a pointer, then vectors of two and scalars, no padding.
        assert_eq!(std::mem::size_of::<PreparePush>(), 48);
        assert_eq!(std::mem::offset_of!(PreparePush, output_image), 24);
        assert_eq!(std::mem::offset_of!(PreparePush, slot), 32);
        // On by default; off, the record names no lamp.
        assert!(HeightLightSettings::default().lamps);
    }

    #[test]
    fn the_bounce_is_grey_unless_a_look_says_and_keeps_its_amount() {
        // A scene that says nothing: grey to the bit, and the cubes' colour laid on, as before.
        let settings = HeightLightSettings::default();
        assert_eq!(bounce_colour(settings.bounce_blue), (1.0, 1.0));
        assert!(settings.cube_tint);
        // Less blue: the green rises so that the luminance stays one, whatever the blue.
        for blue in [0.2_f32, 0.45, 0.6, 0.75, 1.5] {
            let (green, b) = bounce_colour(blue);
            assert_eq!(b, blue);
            let luminance = 0.2126 + 0.7152 * green + 0.0722 * b;
            assert!((luminance - 1.0).abs() < 1e-6, "{blue}: {luminance}");
        }
        // Out of range: held to it.
        assert_eq!(bounce_colour(0.0).1, 0.2);
        assert_eq!(bounce_colour(9.0).1, 1.5);
    }
}
