//! Forge's Vulkan layer.
//!
//! Vulkan 1.3 baseline (dynamic rendering, synchronization2, timeline semaphores, buffer
//! device address, descriptor indexing) with mesh shaders and ray queries as optional
//! features detected at device creation. Shaders are Slang, compiled by `slangc` into a
//! content-addressed cache. Every buffer carries its device address so shaders can walk the
//! scene through pointers instead of descriptor sets (see `shaders/meshlet.slang`).
//!
//! `unsafe` is unavoidable here: every Vulkan call is `unsafe` in `ash`. Each block carries a
//! `SAFETY:` note stating the Vulkan-level invariant it relies on.

#![allow(unsafe_code)]

mod accel;
mod bindless;
mod commands;
mod device;
mod display;
pub mod dlss;
mod error;
mod exact_mix;
pub mod ffx;
mod frame;
#[forbid(unsafe_code)]
pub mod graph;
#[forbid(unsafe_code)]
pub mod headless;
mod instance;
mod memory;
mod memory_report;
pub mod nrc;
pub mod nrd;
mod pipeline;
mod process;
mod shader;
#[cfg(all(feature = "dlss", windows))]
mod streamline;
mod swapchain;
mod timers;

pub use accel::{
    AccelerationStructure, BlasBoxes, BlasOpacity, BlasTriangles, DynamicBlas, DynamicTlas,
    MicromapTriangle, OpacityMicromap, opacity_index,
};
pub use ash;
pub use ash::vk;
pub use bindless::{
    BINDING_SAMPLED_IMAGES, BINDING_SAMPLERS, BINDING_STORAGE_IMAGES, SAMPLED_IMAGE_CAPACITY,
    SampledImageId, SamplerKind, StorageImageId,
};
pub use commands::Commands;
pub use device::{
    Device, DeviceFeatures, DeviceOptions, MeshShaderLimits, PreferredGpu, QueueKind, VENDOR_NVIDIA,
};
pub use display::DisplayCaps;
pub use dlss::{Dlss, DlssFrame, DlssImage, DlssImages, DlssMode, DlssToken};
pub use error::{GpuError, Result};
pub use ffx::{FFX_LOADER, Ffx, FfxFrame, FfxImages, FfxPick};
pub use frame::{FRAMES_IN_FLIGHT, FrameSlot, Frames};
pub use gpu_allocator::MemoryLocation;
pub use graph::{
    BufferAccess, BufferHandle, FrameGraph, GraphBuffer, GraphImage, GraphStats, ImageAccess,
    ImageHandle, PassBuilder, RawImage, RenderGraph, ResolvedImage, ResourceState, Resources,
    TransientBufferDesc, TransientDesc,
};
pub use headless::{Headless, f16_to_f32, readback_image};
pub use instance::{Instance, Surface, validation_errors};
pub use memory::{Buffer, BufferDesc, Image, ImageDesc, STAGING_CHUNK, TransientHeap};
pub use memory_report::{BUDGET_WARNING, HeapReport, MemoryCategory, MemoryReport};
pub use pipeline::{
    ComputePipelineDesc, FullscreenPipelineDesc, MeshPipelineDesc, Pipeline, VertexPipelineDesc,
};
pub use process::end_process;
pub use shader::{ShaderCompiler, ShaderEntry, ShaderStage, WarmProgress};
pub use swapchain::{HdrMetadata, Pacing, SurfaceMode, Swapchain};
pub use timers::{GpuTimerSlot, GpuTimers, GpuZone, MAX_MARKS_PER_FRAME};
