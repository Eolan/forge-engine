//! Forge renderer.
//!
//! The meshlet path (task/mesh shaders, frustum + cone + two-pass hierarchical-Z
//! occlusion, the visibility buffer and its compute resolve), a starfield background with a
//! planet under a physical atmosphere, diffuse light from probes updated by ray queries, TAA
//! or DLSS, physical exposure with histogram metering and the display transform. Everything
//! is driven from device-address buffers and the global bindless set of `forge-gpu`.

#![forbid(unsafe_code)]

pub mod aces2;
pub mod atmosphere;
pub mod blit;
pub mod bloom;
pub mod cell_record;
pub mod cell_stream;
pub mod cells;
pub mod clouds;
mod columns;
pub mod dds;
pub mod debug_hash;
pub mod decals;
pub mod diffuse_bounce;
pub mod display;
pub mod dust;
pub mod environment;
pub mod exposure;
pub mod ffx_shadows;
pub mod ffx_upscale;
pub mod fog;
pub mod fsr;
pub mod glass;
pub mod grass;
pub mod gtao;
pub mod height_light;
pub mod holograms;
pub mod impostor;
pub mod lamps;
pub mod linear_capture;
pub mod liquid;
pub mod local_exposure;
pub mod material;
pub mod meshlet;
pub mod mipcheck;
pub mod night;
pub mod nrc;
mod opacity;
pub mod parallax;
pub mod particles;
pub mod placement;
pub mod precision;
pub mod probes;
pub mod raytrace;
pub mod reflection_cubes;
pub mod reflection_history;
pub mod restir;
pub mod screen_gi;
pub mod settings;
pub mod shadow_atlas;
pub mod shadow_rings;
pub mod shallow;
pub mod sharc;
pub mod skin;
pub mod sky;
pub mod skybody;
pub mod skybox;
pub mod smoke_bake;
pub mod splashes;
pub mod starfield;
pub mod streaming;
pub mod sun_shadow;
pub mod surface_cache;
pub mod taa;
pub mod texture_stream;
pub mod textures;
pub mod tonecheck;
pub mod upscale;
pub mod view_reach;
pub mod visibility;
pub mod wakes;
pub mod water;

pub use atmosphere::{Atmosphere, AtmosphereFrame, AtmosphereParams};
pub use blit::blit;
pub use bloom::Bloom;
pub use cell_record::{CellRecord, CellSets, CellSystems};
pub use cell_stream::{
    CellSource, CellStreamConfig, CellStreamStats, CellStreamer, LoadedCell, SharedMeshes,
};
pub use cells::{CELL_SIZE, CellPos};
pub use clouds::{CloudParams, CloudShadow, Clouds};
pub use decals::{Decal, DecalAlpha, DecalKind, DecalSet};
pub use diffuse_bounce::DiffuseDenoiser;
pub use display::{
    Display, Grading, GradingEncoding, HdrOutput, OutputEncoding, ToneTables, Tonemap,
};
pub use dust::{DustParams, DustVolume};
pub use exposure::{AutoExposure, LuminanceHistogram, LuminanceMeter, exposure_from_ev100};
pub use ffx_upscale::FfxUpscaler;
pub use fog::{DistanceFog, FogBox, FogParams, FogVolume, GlobalFog};
pub use forge_gpu::DlssMode;
pub use fsr::{FsrGroup, FsrMode, FsrUpscaler};
pub use glass::{
    Glass, GlassCapacity, GlassLook, GlassPanes, GlassParams, NO_LAMP, PaneSetId, drawn_curtain,
};
pub use gtao::{Gtao, GtaoParams};
pub use holograms::{HologramPanes, HologramParams, HologramRow, Holograms};
pub use liquid::{
    FRESH_FOAM_LIFE, LIQUID_MAX_OBSTACLES, LIQUID_MAX_SUBSTEPS, Liquid, LiquidDrawParams,
    LiquidHole, LiquidLook, LiquidMode, LiquidObstacle, LiquidSolver, LiquidState, LiquidStats,
    LiquidStep, LiquidTank,
};
pub use local_exposure::{LocalExposure, LocalExposureRead, LocalExposureSettings};
pub use material::motion::{Flipbook, Glow, MaterialMotion, Slide, Slideshow};
pub use meshlet::{
    AmbientLight, CubeLight, CullCamera, CullFlags, DiffuseForDenoiser, DrawTargets,
    DynamicCapacity, FrameStats, GeometryPath, InstanceOcclusion, LampShadows, MAX_PICKS, MeshId,
    MeshRays, MeshletRenderer, MeshletScene, MeshletSceneBuilder, MoverTransform, MoversFrame,
    Picked, PickedInstance, PickedWhat, PlanetView, RayRequests, SceneEdit, SceneEditor, SunRings,
    SunShadowRays, SwRaster, Visibility,
};
pub use nrc::{NrcCache, NrcLight};
pub use particles::{Burst, DrawKind, Effect, Emitter, ParticleParams, ParticleStats, Particles};
pub use probes::{
    ProbeLight, ProbeParams, Probes, RegionCapacity, RegionHit, RegionKind, RegionSetId,
    RegionVolume, RoomGridParams, region_at, region_thrown,
};
pub use reflection_history::{ReflectionHistory, ReflectionHistoryFrame};
pub use restir::{LampDenoiser, LampRestir, RestirLight, RestirParams, RestirSettings};
pub use shallow::{
    ShallowColumns, ShallowGrid, ShallowLayer, ShallowParams, ShallowState, ShallowStats,
};
pub use sharc::{Sharc, SharcLight};
pub use skin::{HeightField, SkinBlend, skin_vertex};
pub use sky::{GroundSky, SkyFrame, SkyLight, SkyNight, SkyParams, sh_irradiance};
pub use skybody::{SkyBody, SkyBodyView};
pub use skybox::{SkyBox, SkyBoxPlanet, sky_from_body};
pub use splashes::{
    SPLASH_CAPACITY, SplashFoam, SplashParams, SplashSource, SplashStats, WaterSplashes,
};
pub use starfield::Starfield;
pub use streaming::{Residency, StartView, StreamingConfig, StreamingStats};
pub use sun_shadow::{
    DENOISED_SUN_RADIUS, ShadowDenoiserKind, SunShadowCamera, SunShadowDenoiser, SunShadowFrame,
};
pub use surface_cache::{CacheLight, SurfaceCache};
pub use taa::{HDR_FORMAT, Taa, TaaFrame};
pub use upscale::{DlssUpscaler, UpscaleCamera};
pub use view_reach::ViewReach;
pub use wakes::{MAX_WAKES, WakeFrame, WaterWake, WaterWakes};
pub use water::{
    MAX_FLOATERS, MAX_POOL_SAMPLES, SeaWater, WATER_MIPS, WATER_SIZE, WaterCascadeDesc,
    WaterCascades, WaterCaustics, WaterFloater, WaterFrame, WaterLake, WaterMouth, WaterPool,
    WaterPoolOnGpu, WaterRiverPoint, WaterSample, WaterShore, WaterShoreTrain, WaterStone,
    WaterSurface, WaterSurfaceParams, WetGround,
};
