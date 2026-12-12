; players with inertialized switches and a blend space, packed clips, two-bone IK (towards a pole), a look-at, and foot-down events (`FootDown`, `Footfall`, #167). GPU skinning lives in `forge-render` (`skin`, below). Planned: motion matching # Forge — Architecture

Forge is a professional-grade engine for very large procedural worlds (islands, continents,
planets, universes) shared by several players, built one system at a time. Each system gets a
research file (`docs/research/`), a numbered set of decisions (`DECISIONS.md`), a demo with
measured numbers (`docs/demos/`) and tests before the next system starts.

This document is the map. It is updated whenever a system lands; `ROADMAP.md` says what comes
next and `RESEARCH.md` indexes the evidence.

## 1. Principles

**P1 — The GPU owns the geometry.** The CPU decides *what exists* and hands the GPU pointers;
the GPU decides what is drawn. Culling (frustum, normal cone, occlusion), level of detail,
instancing, amplification (grass, clutter, tessellation) and eventually visibility resolution
all run in compute and mesh shaders from device-address buffers. Geometry shaders are never
used: they serialise output and are the stage mesh shaders replaced. Every GPU-driven path
has a compute + indirect-count fallback that produces the same pixels (for the geometry
since issue #5: culling runs in compute for both, and the compacted cluster list is drawn by
mesh shaders or by one `vkCmdDrawIndexedIndirectCount`, 0 pixels apart).
*(research: gpu-geometry.md; demo: meshlets)*

**P2 — One material, every consumer.** A material is one record that the renderer, the physics
engine, the audio engine, gameplay and the weather system all read: look, friction and
restitution, density and penetrability, footstep/impact sound set, gameplay tags (slippery,
sinkable, deformable, flammable, climbable) and a runtime weather state (wet, frozen, snow
depth). Ice slips, snow takes footprints, brick sounds like brick because the asset says so,
never because a designer wired it per object.
*(research: vegetation-materials.md §8, physics-fluids.md, audio.md)*

**P3 — Deterministic by construction.** Anything the client and the server both compute (world
generation, simulation) is a pure function of seeds and inputs: no platform math
(`forge_core::dmath`), no shared random generators (`forge_core::Seed`), no dependence on
thread timing (results merged by index). Determinism is tested in CI at one worker and at
six.
*(research: task-system.md, RESEARCH.md §3)*

**P4 — Two precisions, nested frames.** Positions are `f64` inside a hierarchy of reference
frames (integer sector grid → star system → body → construct); the GPU only ever sees `f32`
relative to the camera or a nearby anchor; depth is reversed-Z with an infinite far plane.
Origin rebasing is not used (it breaks in multiplayer). 1 unit = 1 metre, right-handed,
+Y up, −Z forward.
*(research: large-worlds.md)*

**P5 — Nothing waits inside a job.** The job system runs continuations on dependency
counters; a thread that must wait helps instead of sleeping. The pool leaves cores free for
the main, render and audio threads: a worker on every hardware thread is a worker too many
(measured: 103 missed audio deadlines in 471 versus 0).
*(research: task-system.md; demo: task-bench)*

**P6 — Rules are data.** World generation, placement, materials and behaviours are authored as
data (graphs, tables, grammars) evaluated by fixed engine mechanisms, hot-reloadable, cached
by content hash. Shaders are compiled from source at run time in development for the same
reason.
*(research: RESEARCH.md §2, §6)*

**P7 — Measure the distribution.** Every demo reports p50/p99/max and never a mean. GPU time
comes from timestamp queries, CPU time from Tracy zones, and both are read back without
stalling the queue.

**P8 — Client and server share the simulation crates.** The server is authoritative; the
client predicts. Both link the same `forge-sim`, `forge-physics` and `forge-procgen` and
must produce identical results (P3).
*(research: netcode.md)*

**P9 — Bricks from the previous projects are lifted, not linked.** Proven pieces of
`world`, `tropical-island` and `shooter` (seeds, deterministic math, hydrology, cube-sphere,
DLSS hook, netcode lessons) are ported into Forge crates with their tests, never depended on
in place.

**P10 — Demos are the milestones.** A system exists when its demo runs on both machines with
the numbers in its doc. Docs live in `docs/`; each demo doc records the machine, the driver
and the date next to every number.

## 2. System map

```
                 ┌──────────────────────── tools / editor (later) ────────────────────────┐
                 │                                                                        │
  procgen ──► world (frames, partition, streaming, LOD, materials) ──► sim (ECS, gameplay) │
     │              │                    │                      │           │             │
     │              ▼                    ▼                      ▼           ▼             │
     │           render ◄──── geom     physics ◄──── animation      audio       net       │
     │              │                                                                     │
     └──────────►  gpu  (instance, device, memory, swapchain, shaders, frames, commands)  │
                    │                                                                     │
                   task  (workers, counters, scopes, graphs, blocking pool)               │
                    │                                                                     │
                   core  (seeds, deterministic math, hashes, handles, time)               │
```

| Crate | Status | Contents |
|---|---|---|
| `forge-core` | built | `Seed`/`SplitMix64`, `dmath` (libm-backed), `fixed` (fixed point through 128-bit products and the CORDIC: what the CPU and the GPU agree on to the bit, D-016), `hash` (pcg3d/pcg4d/mix64), generational `Handle`, the material record (`material`: `Material` with render, physics, sound and tag layers, `MaterialTable`, D-007; the sound layer naming the foley surface since 2026-10-23; the render layer's reflectance since #56, the ice's bubbles since #61), `derived` (products kept on disk by their inputs and the digest of the code that makes them, #208, under one `cache/` root, #213; `FORGE_CACHE_DIR` puts it elsewhere, #289), `pack` (what the caches store, packed, #215: LZ4 blocks through `lz4_flex`, byte planes, and a lossless codec for `f32` grids that predicts each sample from its neighbours; decoded in parallel), `activity` (what the engine is busy with: tasks any system begins and ends on any thread with a label and a count, and the steps done, kept per system; the loading screen shows them, 2026-10-21) |
| `forge-task` | built, measured | work-stealing pool with 3 priorities, `Counter` continuations, `scope`/`join`/`par_*`, `TaskGraph`, `BlockingPool`, `Task<T>` |
| `forge-gpu` | built | `ash` Vulkan 1.3+ device (mesh shaders, ray query, min-reduction samplers, memory budget, doubles in shaders, discrete or integrated detected), acceleration structures and ray queries (`accel`: BLAS and TLAS builds, reached by device address, a BLAS of boxes whose primitives a ray's query loop tests itself (`BlasBoxes`, D-114), and a TLAS rebuilt every frame inside a graph pass, `DynamicTlas`, #79; a BLAS refitted in place every frame over positions a pass rewrites, `DynamicBlas`, #165; D-029), `gpu-allocator` with every allocation counted by category and every host write counted as upload (`memory_report`: per-heap usage and budget from `VK_EXT_memory_budget`, issue #9), RAII `Buffer`/`Image`(with mip views)/`Pipeline`/`Surface`, swapchain, Slang compiler with cache (and, since #25, the list of entries a program asks for, compiled ahead behind the loading screen after a shader change), the global bindless set (sampled/storage images, samplers), mesh, vertex and compute pipelines, indirect dispatches and indexed indirect-count draws, `DeviceOptions` (mesh shaders left off for `--force-fallback`), device selection that checks every feature it enables and the bindless limits and names what a skipped GPU lacks (#67), limits read from the device (the acceleration structures' scratch alignment, the mesh draw's workgroup total), graphics, async compute and transfer queues (`QueueKind`, #77), `Frames` (a timeline semaphore per queue, 2 in flight, GPU timestamps per submission, deferred deletion), safe `Commands`, and the **render graph** (`graph`: declared accesses → derived barriers, transient images and buffers aliased in one heap (#78, `FORGE_GRAPH_POISON` to show a stale address), per-pass profiler zones, host reads declared for readbacks, acceleration structure builds and the ray queries reading them (#79), `Custom` accesses for third-party work, a queue per pass with the batches and the waits between queues derived; D-020), and `dlss` (DLSS through NVIDIA Streamline's interposer behind the `dlss` feature: modes, render sizes, tagging graph images, evaluation inside a graph pass; D-024), `ffx` (AMD's FSR through the FSR SDK's signed DLLs behind the `ffx` feature: the FFX API's versions, a context by major version, the upscale recorded inside a graph pass; D-082); a **headless device** (`Headless`, 2026-10-25) with no window, its frames submitted without a swapchain, for the pass tests in `cargo test` (`FORGE_GPU_TESTS=1`; docs/PROCESS.md, "The pass tests") |
| `forge-geom` | built | meshlet building and the cluster LOD DAG (`meshopt`; `check::stacked_faces` finds the faces standing a few centimetres in front of another facing the same way, which the DAG folds, #309; skinned meshes cooked as one level of roots with each cluster vertex's joints and weights, `skin`, #165, and displaced grounds as such meshes of one joint whose clusters keep their own bounds, grown by how far the ground rises and sinks, #185; material sections through it, #41, D-027), 128 KiB cluster pages (`page`, D-025; the positions snapped to a power-of-two grid the mesh shares and bit-packed per cluster since #218, D-055, the skinned meshes' 16-byte records aside; a mesh with texture coordinates adds a UV stream to each cluster, 16-bit over the cluster's range, D-047), the mesh cache (`cache`; its pages packed one by one since #215), procedural meshes (asteroid, fractured chunks with their fracture faces as section 1 since #60 and #62, the city's props and terrain, a heightfield with cells drawn finer and the coarse cells around them stitched as fans, for the island's river channels, #105, and drawn in tiles that are the whole mesh to the bit, normals included, #106, the island's stones by their rock: granite's corestones, slabs and tors, limestone's bedded and jointed blocks, #130; rounded boxes, #136), `model` (glTF 2.0 models through the `gltf` crate: the binary form, its meshes in the scene's frame with their primitives as material sections, #138; `PropKind::Imported` cooks them; named empties kept as points, a joint's pivot, #143; texture coordinates, the embedded images and each material's textures with their samplers and transforms, what Forge cannot draw yet listed, D-047; `.gltf` files with the buffers and images beside them, `load_gltf`, D-048), `fracture` (a convex solid cut into the Voronoi cells of points in it, each a convex polyhedron and a mesh with its cuts as section 1, in `f64` without trigonometry so the pieces are the same bits everywhere, #142), `flora` (a grown plant meshed: its wood, its crown's lumps and leaf cards, the opaque proxy the probes meet, #296, #297, the closed crown shells for the middle of D-075's ladder, `grown_shells`, #302, and the shadow proxy the far shadow rays meet, `grown_shadow_proxy`), `proxy` (a streamed cell's meshes merged into the one mesh standing in for it far away, each part's material rows kept as sections from the lowest, D-077, #338), `street` (a street lamp and its lenses' places, #296), shared GPU layouts |
| `forge-render` | built (phase 1) | `MeshletSceneBuilder`/`MeshletScene` (many meshes, instances, an instance's own texture: a planet tile's normal map; a scene that takes and frees meshes in place, its tables reserved at a capacity, a worker's `SceneEditor` writing what no frame reads and the frame publishing the rest, `MeshletScene::apply`, #220), `MeshletRenderer` (cluster LOD DAG, instance and cluster culls in compute appending in a fixed order, drawn by mesh shaders or the indirect-count fallback (`GeometryPath`, issue #5), a software rasteriser for dense clusters (#3), two-pass HZB occlusion from the previous frame's pyramid (#33), whose pass 1 lists what it leaves to pass 2 (#92), instance occlusion and cells of 64 instances (#38), cluster pages resident or streamed through a pool (`streaming`, #36, D-025), the start view's pages loaded before the first frame (#121), movers: the instance table's last records written every frame from a ring the CPU fills, their cells and their motion vectors (#79), reserved by each system that moves instances and written by reservation (`set_movers_at`, `commit_movers`, #314), only the records that changed rebuilt and a ring slot written what it lacks (#344), static instances shown, hidden and moved at run time with the static TLAS updated in place (`allow_static_edits`, `set_static_transform`, `set_static_visibility`, #323), a pool of movers static instances are promoted to while they move and demoted from when they stand still (`reserve_mover_pool`, `promote`, `demote`, a dynamic scene's through its editor: the record hidden and the mover shown on one frame, and back, #338), a streamed cell's record (`cell_record`: its rooms, panes and lamps added beside its scene edit and taken out as one, `CellSystems`, #338), the cells streamed round the viewer (`cell_stream`: a worker holding the editor, D-037's plan and a game's `CellSource`, its edits taken by the frames with their cells' records, `CellStreamer`, #338 step 4, D-077; a far cell shown by its proxy, `CellSource::load_proxy`, swapped with its content in one edit), the visibility buffer and its resolve by material class (#20, D-026), statistics), `material` (the GPU material table, `TextureSet`, stock rock and ice rows; `ModelTextures`: a model's materials as rows, their maps read by UV with glTF's metallic-roughness model, D-047), `textures` (procedural tileable textures with mips; a model's PNG and JPEG images decoded with theirs), `mipcheck` (the resolve's texture LOD against a fragment shader's), `sky` (sky-view table, the sky's irradiance in nine SH coefficients (#47), aerial perspective, compose, the cloud layer laid over the sky (#145); D-023; the tables on the async compute queue, #77), `night` (the key light from the sun to the Moon, the reference illuminance, the Moon's disc and the stars, #164, D-046), `bloom` (the downsample/upsample chain; D-022), `gtao` (ambient occlusion from the depth, after XeGTAO; D-030), `dust` (a froxel volume of sunlit dust, shadowed by rays; D-032), `raytrace` (BLAS per mesh from its DAG, a ground in tiles cut at one error as one mesh, #106; TLAS over the instances, and the movers' own rebuilt every frame and traced after it, #79; what sees an instance, the picture and each world of rays (shadows, probes, mirrors), by its flags and the TLAS's masks, #301; a mesh's cut-out sections in a second, non-opaque geometry of its structure, #307, with their opacity micromaps baked from their rows' alpha where the device has them (`opacity`, #333); D-029), `probes` (diffuse light from DDGI probes in cascades around the camera, updated by ray queries on the async compute queue; D-036, #77), `Taa` (the jittered HDR target and the motion vectors, a compute pass so the serial frame repeats (#161); its own resolve and sharpening removed by D-070), `DlssUpscaler` (DLSS, the scene drawn at its input size), `FsrUpscaler` (AMD's FSR 3.1 through a Forge bridge, wherever DLSS does not run, D-070), `FfxUpscaler` (FSR 4 through AMD's DLLs on AMD's cards that offer it, in `FsrUpscaler`'s place, D-082), `Starfield` (stars, nebula, a physical sun disc, a planet under its atmosphere), `Atmosphere` (Hillaire 2020 transmittance and multiple-scattering tables as graph passes, the per-pixel march for views from space), `LuminanceMeter` + `AutoExposure` (histogram metering, EV100), `Display` + `Tonemap` (AgX, ACES fit, PBR Neutral, ACES 2.0 as run-time data), `aces2` (ACES 2.0's output transform ported from OpenColorIO and its baked table, #76), `tonecheck` (both ACES 2.0 paths on the GPU against the CPU), `water` (the sea's FFT cascades on the async compute queue, checked against `forge_procgen::Ocean`, and its surface: a clipmap drawn after the sky's compose, whose mirror and shadow rays `MeshletRenderer::trace_requested` traces, and the shore: the waves damped by the floor, trains that shoal and break, the wet sand the resolve's layered ground computes from the same swash (`shaders/shore.slang`), and the rivers: ribbons from `forge_procgen::river`, level water in the channels the island's mesh carves, flow-mapped, parted around the stones in them and around what floats in them this frame (`WaterSurface::set_floaters`, the flow relative to each, #107) and blended over the bed in the same pass, their water carried out into the sea in a plume at their mouths, and the lakes: a plane each at its level clipped to its mask, shaded as the rivers' water; a pool (#144): a simulated grid's surface, depth and flow uploaded each frame, two triangles between each four samples, faded where it thins, shaded as the rivers' water; the sea optional (`set_sea`); D-038, #105; and the wakes of what moves through the lakes and the sea, `wakes`: wave particles carrying packets of waves on the async compute queue, splatted into a field of heights around the camera whose slopes the surface adds, #107; the spray where it splashes, `splashes`: ballistic particles in a ring handed out in order, emitted and moved on the async compute queue, drawn as streaked sprites at least a pixel wide with a reactive mask for TAA, #107, and grains of the ground a slipping wheel throws, coloured and lit as lumps, #192; and the view from under the water: the water the camera is in (the sea's, or a lake's or a river's the CPU finds), the surfaces from below with Snell's window, the water between the camera and what it meets, and the waves' caustics on the floor, which the resolve's layered ground takes from the cascades' slopes, #108); `shallow` (#162: the GPU's shallow-water layer, the column model's scheme on a finer grid, pulled towards the columns each frame and drawn as the pool, D-044); `clouds` (#145: a layer of cumulus behind `--clouds`, ray-marched at half resolution from a weather map and Perlin–Worley and Worley volumes in 2-D atlases, lit by the sun through the air and octaves of multiple scattering, blended with last frame's; their shadow map, 30 km round the camera, which the resolve multiplies into the sun's light; and the sky's light with them in it, a copy of the sky-view table with the clouds laid over it and its irradiance, for the resolve, its reflections and the probes, #163); skinned meshes (`skin`, #165): movers whose clusters' vertices a pass bends by four joints each every frame before the culls, writing the pool, the ray tracing's copy (its BLAS refitted) and the previous positions the movers' motion vectors read, and displaced meshes raised by height fields the CPU gives when they change, their normals the fields' slopes and the slopes they add (#185's deformable ground); a ground window (#197): the terrain's fragments in a rectangle dropped through the cut-outs' raster, a displaced mesh standing in for it shaded where it stands; ladders (D-075 step 2, #302): a mesh names its next step (`set_ladder`), followed down up to three crossings (#332), the instance culls measure each instance's sphere on screen and append its mesh's work, the next mesh's or, crossing a band, both, whose clusters take the cut-outs' raster and keep each pixel's one of the two by the frame's noise (a dithered crossing DLAA averages; the rays keep the mesh itself), or a ladder to nothing (`set_fade`, #343: a mesh dissolving away under a size on screen, the furniture inside far buildings); far shadows (D-075 step 3, `set_far_shadows`): the shadow rays from points past a distance meet a world of their own (`RAY_SHADOW_FAR`, `Visibility::far_shadows`), a tree's opaque proxy in place of its cards; crowns as volumes of leaves (D-114 step 1, `add_crown_volume`, `shaders/crowns.slang`): spheres in a structure of boxes, with the plants' wood in a top-level structure of the crowns' own that the far shadow rays trace after the scene's, a sphere taken at random by the ray's chord through it, the opaque proxies kept for the shadow rings and the impostors; particles (`particles`, D-064, #271): effects as data (`data/particles.toml`), streams and bursts born at fixed times in a ring handed out in order, moved and lit once each (a sun ray, the sky) on the async compute queue, drawn as soft noise-eroded puffs shaded against the sun, smoke and glow in one premultiplied blend, over the splashes' reactive mask; impostors (`impostor`, D-075 step 4, #302): a mesh baked on the GPU from 8 × 8 directions of a hemi-octahedral layout into atlases of its base colour, its normals, and its leaves' Fresnel weight and depth (`ImpostorBake`, the resolve's `BAKE_ALBEDO` and `BAKE_NORMAL`), drawn after the resolve where its meshes fade (`Impostors`), lit by one shadow ray, the sky and the probes' light looked up once a tree; grass near the camera (`grass`, D-075, #300, behind a game's `set_grass`): blades from a region's map of 0.5 m cells, a pure function of their cell and index, standing in the ninths of a cell their lawn holds and out to the reach (50 m in the village) with none thinned, culled in a fixed order round the camera, drawn into the visibility buffer by mesh shaders (the fallback: one draw) under ids of their own (the top bit) and rebuilt by the resolve from them alone, at least a pixel wide with their covered share kept by noise, their normals and contrast converging to their clump's with distance, swayed by a wind with their pixels' motion written ("grass/motion"), met by no ray; decals (`decals`, D-074, #304): boxes that colour the static surfaces in the resolve, found in a world grid of 4 m columns built once; lamps (`lamps`, D-065 steps 1–3, #270): small sphere lights in candelas and kelvin balanced for 3 200 K, the 64 nearest the camera each frame and every other street lamp without a shadow ray, the share of its light the 64 leave (`FarLamps`, 8 m columns, #284, made again at run time by `set_far_lamps` when a streamed cell's street lamps come or go, #338), a scene that streams keeping its lamps by stable ids in a `LampTable` (a cell's lamps a set, a removed set's places dark, the ids the clear panes name), each naming the probes' regions it lights (a house's rooms as the light lists, sorted (region, lamp) pairs a pixel binary-searches), a pixel lit by its region's three strongest lamps and one picked from the others by its light, a shadow ray each to one of the sun's Vogel points on its sphere, added where the sun's light is (`sun_light`), and the probes' and mirror rays' hits by one picked lamp; clear glass (`glass`, D-065's part 4, #270): the panes of the rooms whose insides are drawn left out of the visibility pass (`RenderLayer::drawn_after`, whose fragments the cut-outs' raster drops; the rays still meet the row), drawn after the sky's compose and the water, premultiplied over the room behind, their mirror rays traced as the water's (`trace_requested`), a lit room's glow fading in on them past the frame's lamps, the panes moved or hidden by id (#325) and, for a scene that streams, added and removed by sets (`Glass::with_capacity`, `add_panes`, #338: corners and panes from free ranges, a removed set's given back once no frame in flight draws it, its pane ids keyed for a look that comes back the same); ReSTIR DI (`restir`, D-065): NVIDIA's RTXDI through Forge's own bridge where `rtxdi-sdk/` is, each pixel's lamp light resampled over its candidates, its last frame and its neighbours, of every lamp for the comparison with the light lists (`--lamp-restir`) or of the street lamps alone, however far (`--street-restir`, until its light has a denoiser); every renderer declares graph passes, none writes a barrier. Next: lighting tiers (a denoiser for ReSTIR's light, the probes' reflections, NRD) |
| `forge-world` | started (phase 2, 2026-09-26) | `frame` (`f64` positions in a tree of frames: sectors of an `i64` grid of 2⁴⁰ m, systems, bodies, constructs; a position restated in any frame through the lowest common ancestor, exactly across sectors; D-004), `cells` (a position as an integer cell of 1 km and an `f32` offset, the form the GPU instance table and frame block store, #93), `partition` (the flat grid and the equi-angular cube sphere cut into square cells at quadtree levels; `dmath` for the transcendentals, D-016), `cell_id` (`u64` names of those cells: kind, level, face, x, y; parents and children by arithmetic), `streaming` (the cells a viewer wants per level within a reach in cells, loads best first and unloads with hysteresis; past the reach and within the proxies', a cell wanted as its proxy and swapped with its content each way with hysteresis, D-077). Planned: cell persistence, the weather state (D-034 puts the material table in `forge-core`) |
| `forge-physics` | started (phase 3, 2026-10-02) | Jolt Physics 5.6 (D-009) vendored in `third_party/jolt` and built by `cc` with cross-platform determinism and double precision, behind a narrow, batched C layer of Forge's own (`cpp/forge_jolt.h`, after JoltC) bound by hand: shapes (box, sphere, capsule, cylinder, convex hull, static mesh, offset), bodies, the step, transforms and velocities of many bodies per call, sleep, impulses, forces, a ray cast, the whole state saved and restored, a hash of transforms to the bit (#136); `buoyancy` (#138): closed hulls cut at the water's surface, the pressure on each submerged piece, pressure and skin drag, radiation damping near the surface, after Kerner 2015, with no transcendental function; forces through points and torques for many bodies in one call; characters (#139): Jolt's `CharacterVirtual`, a capsule on its feet that steps up stairs, keeps to the ground, stops at steep slopes, rides what moves and pushes what it meets, saved and restored with the world and numbered per world; vehicles (#140): Jolt's `VehicleConstraint` with its wheeled controller (four wheels on springs found by a cylinder cast, front steering, a geared engine through a differential, brakes and a handbrake, anti-roll bars), saved with the world; a shape's centre of mass read and moved (`with_center_of_mass_at`); `aero` (#141): lift and drag on flying surfaces, each a plate in its body's frame with its incidence from the airflow, the thin-wing law to the stall then a flat plate's, induced and broadside drag, control surfaces as added incidence, no transcendental function; joints (#142): fixed and distance constraints, per joint the impulses it carried in the last step, broken and mended, their solver iterations raised for a tall stack, saved and restored with the world, whether broken or not; ragdolls (#143): Jolt's ragdoll of parts held by ball joints and hinges with their limits, a part not colliding with its parent, motors of a stiffness in N·m a radian driving it to a target pose, limp at zero torque, each part's joint scaled by a strength (`drive_ragdoll_with`, D-012's hit reactions, 2026-10-24); `shallow` (#144): D-009's authoritative column model, water depths on a grid and velocities on its faces (after Müller-Fischer 2008: semi-Lagrangian velocities, upwind fluxes scaled to what each cell holds, the surface's slope), the volume kept, saved and digested, a `Water` for the buoyancy, and what floats pushing the water aside (#151: its volume under it a thickness the slopes see); a shape's mass, and a ray among the fixed bodies alone (#167: the ground under a foot, from inside it); `deform` (#185, D-007): a layer of snow, sand or mud over a hard base as a grid of its thickness, a pad pressed in as deep as its pressure sinks it, what it pushes out packed or heaped in a rim, the ground about it slumped to the material's steepest slope, a rolling wheel's patch swept along its travel (#186), moved whole points to follow a player (`Layer::move_to`, #197), no transcendental function; the contacts begun in a step (`World::track_contacts`, `World::contacts`, 2026-10-23: a listener under a lock, sorted after the step, the same list every run) and the bodies' masses (`World::masses`, what an impact weighs), a vehicle's wheel contacts and their loads (#186); height fields edited in place and an object layer felt by vehicles' wheels alone (#187: soft ground); wheels finding the ground with rays (#188); a layer's relief, treads drawn over its thickness (#188); a wheel's spin, and a slipping wheel digging along its round and throwing what it tears behind it (#191). Planned: per-construct spaces, material lookup |
| `forge-anim` | started (phase 3, 2026-10-04) | D-012's clip runtime, in-house (#165): a skeleton (joints in the skin's order, parents, the frames of nodes between them, rest pose, inverse bind matrices) and clips (step, linear and cubic-spline keys per joint) from glTF's skins and animations (an animated node between joints or above a root, not a joint itself, baked into the joint under it at 60 keys a second, #310), sampled into poses kept as three arrays, two poses blended by a weight, on a joint mask or as an additive layer over a reference (`Pose::mix_masked`, `Skeleton::mask_below`, `Pose::add`, #313), the model-space pass and the skinning matrices; a one-shot that holds its end (`Player::play_once`, `finished`); root motion: a clip's travel and turn between two times for a character controller, the pose held in place while it applies them (`Clip::root_motion`, `lock_root`, the turn a twist about +Y, #311); a data-driven state machine (`machine`, #312): action states and their ways out opened by the game's variables and posted events, the most specific way first and never back within an update, each state's animation nodes chosen by their conditions (the most, then priority, then order), nodes extending others, transitions with an in-between clip, events at a node's start, end or a share that set variables or reach the host, a looped node matched to the character's speed, built from TOML or in code; no transcendental function. GPU skinning lives in `forge-render` (`skin`, below). Planned: inertialized transitions, blend spaces, IK, motion matching, contact events |
| `forge-audio` | started (phase 6, 2026-10-16) | headless (#267, D-011): an `AudioEngine` on the game thread sending commands stamped with their frame through a wait-free ring (`rtrb`) to the `Mixer`, which never allocates, locks or frees (what it is done with goes back to be dropped on the game thread); a sample clock and a `TickClock` from simulation ticks; voices from memory or streams, resampled by a Hermite interpolator, with a budget kept by priority then audibility, stolen voices fading out, virtual voices keeping their time; a bus tree with faders and post-fader sends, a look-ahead limiter on the master; equal-power panning by the listener behind a `Spatializer` trait (Steam Audio's slot), distance curves, air absorption and occlusion through Steam Audio's acoustic material presets as three band gains, Doppler; a feedback delay network reverb on aux buses, set by the reverb zone the listener stands in (`zones`); WAV, Ogg Vorbis (`lewton`) and Ogg Opus (`opus-rs`) decoded and streamed through rings a pump refills; rendered offline to buffers and WAV files, or on a mix thread ahead of an output ring; footsteps and impacts synthesised for six surfaces on the engine's maker thread (`AudioEngine::make_off_thread`, started at the next frame, 2026-10-24) or in the call (`foley`: modes, grains, bubbles driven by a contact pulse; two bodies meeting each ring, the softer setting the contact, `Impact::between`, 2026-10-23); ambience beds made in code and streamed from the decode thread (`ambience`: wind, rain, cicadas, birds, the sea, under water; the galleries keep only the sounds of things since #357, `placed_only`), birds perched in the world calling now and then (`ambience::perched`, #357), crossfaded by rules over the hour, the weather and the medium, under water a filter on the world's bus (low-pass, −29 dB, a fifth of the width) and a reverb of its own; Steam Audio's HRTF as a spatializer (feature `steam-audio`, `audionimbus`, the SDK kept out of the repository); recorded birds cut into calls when `tools/fetch-sounds.sh` has fetched them; the `device` feature opens the default output (`cpal`, Windows), which forge-app owns in interactive runs (#318); a cap per family of voices; the `audio-demo` example plays the village live for the owner (`docs/demos/audio.md`). Planned: events, RTPCs, states, HDR loudness, Steam Audio's occlusion and reflections, acoustic values in the material rows |
| `forge-net` | started (phase 5, 2026-10-16) | QUIC through `quinn` with TLS 1.3 (`rustls` on `ring`), a versioned handshake with Ed25519-signed connection tokens checked offline, channels (reliable ordered: a stream each; reliable unordered: a stream a message; unreliable: datagrams, fragmented past 1200 bytes), keep-alives and idle timeouts, and a seeded link conditioner under quinn's socket (loss, a rate and its queue, latency and jitter, reordering, duplication); headless tests on loopback and `net-loopback` (`docs/demos/net.md`, #268); replication (`bits`, `quantize`, `snapshot`, `interest`, `replicate`): 1 cm positions in cells, smallest-three orientations, deltas against the client's acknowledged states in 2-bit size classes, per-client slots, interest by 32 m cells with a margin, a priority accumulator under a byte budget, full states before any delta while one waits, measured by `net-replicate` and over QUIC with 100 clients; the replication layer over QUIC (`layer`: lockstep pictures and writes with its workers, a worker gone covered, `net-loopback --workers`); the client's interpolation (`interpolate`: `Interpolator`, `PlayoutClock`, the `Moment` a shot carries). Planned: the server PC, regions split and merged by load |
| `forge-sim` | started (phase 3, 2026-10-02) | the clock and the inputs (#137): a fixed tick of 1/60 s, commands stamped with their tick and applied in a fixed order, the `Simulation` trait (tick, save, restore, digest), recordings to a file and their replay against the digests, a server and clients that run ahead, predict their own commands and go back to the server's state only when a snapshot's digest is not the one predicted (D-010), an in-process link that delays, jitters and loses packets from a seed; authority between workers (`authority`: the layer's records with owners and epochs, ghosts, handoffs at a tick's end), lag compensation's history (`rewind`), the client's pacing (`PaceClock`), the server's recording with keyframes and replays from any tick (`Recorder`, `Recording::seek`). Planned: `bevy_ecs` storage with the Forge executor, gameplay systems, simulation LOD |
| `forge-mission` | started (2026-10-18, #287) | missions as data (D-072, D-073, record version 2): a RON record of objectives, places, items, counters and one tree of steps (waits on conditions that succeed or fail, in sequence, all together, a race or the background, as Verse combines them, with actions and optional steps), evaluated at the fixed tick with the player's position, saved exactly (a snapshot for rollback, replays and digests) or by stage (what is done, by id, for save games and hot reload into a changed record); proved on the physics lab's playground (`--mission`) |
| `forge-script` | started (2026-10-18, #292) | scripts in Luau (D-072) through `mlua`: a sandboxed host (Luau's sandbox, no io, os, debug or loaders, `require` kept to one folder) that runs a chunk under a budget of interrupts, a deadline and a memory cap, with stub globals and Rust functions, and returns its result or globals as plain Rust data; first used to read data files offline; game scripts (#319: `Game`, handlers of the host's events and ticks, timers counted in ticks, entity handles, the world read through the host's `World` during an event, effects queued as `Command`s stamped with the tick; hot reload, the `"input"` event, the time per event) |
| `forge-flora` | started (#269, 2026-10-16) | the flora off the GPU: `species` (a species as a TOML record, the published height and spread with the crown's shape and a dozen growth parameters; the Mediterranean village's seven, how it is drawn: its leaf spray and its bark's and leaves' tones, and a planted tree's lifted crown, #296), `grow` (a plant grown by space colonisation with Pałubicki et al.'s self-organising vigour and Borchert and Honda's apical control, radii by the pipe model, from its age, seed, site, pruning and wind; a forest's individuals, three ages of three seeds, `individual`, #296), `graph` (the branch graph and its leaf clusters, measures and checks: taper, wood through wood), `place` (plants on a heightfield: the ground's slope, heat by aspect, soil and moisture; each species' habitat, the light under the canopy, spacing by pairs of species; planted rows and groves, then the wild canopy and understorey, region by region), `draw` and `map` (CPU drawings: the species, a placed hillside with its sections; `bin/flora-sheet`); deterministic (D-016), no GPU. Planned: the city's trees by species (D-063 🟡), fauna as behaviour |
| `forge-nav` | started (D-076, #317, 2026-10-19) | navigation for characters: the walk field (`Field::build`, the solid triangles of a tile rasterised into spans per column of 0.10 m, Recast's heightfield: walkable tops with the walker's height free, neighbours joined within its step, a chamfer clearance for its radius), links between places the field does not join (#316's passages: a door, a window, a fence, with a cost and the game's kind), A* over both (integer octile costs, ties by place, a node budget, the reachable place nearest the goal when there is no path), the path pulled straight along walkable lines, `reach` for checks of what was built; passages as data (#316: `Passage`, `Passages`: windows, doors, fences and gaps with their heights and state, the crossing fixed by the kind, the links an archetype crosses, the passage a movement meets for the player's automatic crossing); crossings (#316: `CrossingMotion`, the body carried from its entry by the top to its exit on a curve or along a clip's root path warped onto them, `CrossingSpec` per kind; the shared walker carries it with Jolt's `place_character` and checks the exit with `character_fits`, and crosses on its own what its walk meets); following and avoidance (#317: `Follow` heads for a path's corners and waits at a link; `Crowd` is ORCA with neighbours in a fixed order, a hashed nudge and a turn to the right when blocked, the moves kept to the field; 1,000 people a step in 0.83 ms; people take turns at a door too narrow for two); field tiles (#317: `Tiles`, 25.6 m tiles with a margin, built round the agents, the search and straight lines across them as on one field); no transcendental function (D-016). The village's houses: 152 of 154 rooms reached from the street, 38 ms a house's field, 0.9 ms a path; with their doors shut, entered through a window by a climber |
| `forge-procgen` | started (phase 2, 2026-09-26) | `field` (`Field2<T>`, a square grid with a spacing; sampling, Horn's gradient, a digest), `noise` (gradient noise on an integer lattice hashed with `pcg3d`, `fbm`, ridges: no transcendental, D-016; in 3-D with Perlin's improved gradients for a planet's surface, #220), `island` (stages 1–2 of `docs/research/terrain-genesis.md`: the mask from a distance shaping warped by noise, the uplift (lowered along trunk valleys that gather the island into a few large basins, a lake's bowl on each, #123), hardness and rain fields, an optional wind with orographic rain refreshed from the relief; the whole island as one call, cached on disk), `flow` (D8 receivers with a pinned tie-break, the depressions by the basin graph of Cordonnier–Bovy–Braun each step and by priority flood for the reference and the lakes, the downstream-first stack built by row bands in parallel, integer drainage areas, the buffers kept across steps, the basins, the alluvium's grade to the sea, #123), `erosion` (the implicit stream-power law with `n = 1` in stack order with the rain summed over the catchment, the stack's trees in parallel on `forge-task`, hillslope diffusion, lakes as depressions that fill with sediment; the same bytes with any thread count), `hydrology` (rivers as polylines with Strahler orders and widths, lakes with their level, depth and outlet), `coast` (the signed Euclidean distance to the coast, the sea floor from it, the shore smoothed within a few metres of the sea's level, #106), `river` (each river's course smoothed and settled on its valley's floor into a ribbon of points with its width, depth, speed and a level that only falls, under its banks, and the runs where a lake takes it on, #120, its delta where it runs into one, its water easing flat to the lake's level and its channel widening, #120, and the rounded corners where a tributary meets its river, #119, and on the steep reaches steps and pools, #122, the small rivers brooks of nature's size, #123, and in a large mouth at the sea bars of sand its water runs round, #127), `channel` (the channels carved under that water on cells drawn in quads of a metre, the confluences' corners rounded, the steps' lips holding their pools, the deltas' fans of sand raising the lakes' floors in front of the mouths, the outlets' flooded arms risen into sills, with the ground around them smoothed, and the stones on their beds and the steps' lips), `lake` (the lakes' water: a level plane each over its flooded depression and a sample more; their shores refined by `channel`), `ocean` (the JONSWAP/TMA directional spectrum synthesised by an inverse FFT on the CPU: heights, displacements, slopes, the Jacobian; D-038 🟡's reference; and per tick for what floats, `Ocean::displacement` and `SeaHeights`, #138: the phases only where the spectrum has energy, two fields per transform, the lines on the job system, sampled as the GPU's filter reads them), `layers` (stage 6's first rule: rock by slope and altitude; the island's geology, D-042, #129: granite in the hills, limestone on the low ground and the sea cliffs, karst on its dry slopes), `beach` (stage 6's beaches, #128: shingle on the headlands and under steep land, pale sand in the bays and by the rivers' mouths; black sand only for a volcanic island), `sites` (where the island's loose rocks lie and of which rock, #130: talus under the steep ground in the rock it fell from, tors on the granite's crests, blocks on the karst, few elsewhere; the map the GPU placement draws them from), `preview` (PNGs: height, hillshade, flow, the basins, the overview, the network by order, the coast, the sea); `tools/genesis` runs it (`docs/demos/island.md`) and `city-blocks --island` draws the field. Planned: D∞ moisture, the lake rule (#97), the ×2 amplification per tile, the material rule table and the water mask for the water pass; later ecosystems, settlements (D-039 🟡), grammars |
| `forge-terrain` | started (phase 2, 2026-10-09) | a world's description in, its products out (D-053, #212): `world` (`IslandWorld`, read from `assets/worlds/island.toml` over the code's values, #211), `heights` (the eroded field with its sea floor, its shore smoothed and the rivers' valleys carved), `water` (the rivers as ribbons, their channels, the lakes), `stones` (in the rivers and on their gravel), `layers` (the layer map's painters and the rock sites), `drawn` (the ground drawn finer, the amplification's detail away from the water), `tiles` (the ground's tiles as props for `forge-geom` to cook), `warm_island` (all of them on the loading thread), `planet` (a planet's ground, #220, D-056: `PlanetWorld` from `assets/worlds/earth.toml` or `moon.toml`, an elevation map's mip pyramid with band-limited noise under it, and finer regions read over it (the Copernicus DEM at 90 m over the tour's region), the cut of cube-sphere tiles around a few points (the camera, where it heads), each tile's mesh with its skirt and UVs, and its normal map from the next level's height). Each product is made once a process and kept in `forge_core::derived`'s cache by its inputs and the digest of its source files (`build.rs`); CPU only, deterministic (D-016). The GPU's records, the materials and the placement stay in the demo and `forge-render`. Planned: worlds other than the island, the packages (#214) |
| `forge-app` | built | window, input, a third-person camera's spring arm (`SpringArm`: pulled in at once to what stands between the pivot and the camera, let out smoothly, five rays for a sphere, #315), frame loop (its thread above the normal priority, #220) that owns each frame's `FrameGraph` (swapchain import, demo passes, overlay, capture, present), a loading screen for demos whose start-up is heavy CPU work (`run_loading`, #25: the work runs on a thread, the loading frames do not count; a hammer striking an anvil and a bar of the shaders compiled ahead, #200, at the bottom left since 2026-10-21, with what the engine is busy with written over it (`forge_core::activity`: the shaders compiling above the bar, the longest tasks running and the last step done beside the forge; `FORGE_LOADING_CAPTURE` captures a loading frame); the finishing step on a worker with a `Setup`, the device's queues held by whoever uses them, #201), PNG capture, fly camera, the profiler overlay (F1: GPU and CPU zones, the memory group) and Tracy frame marks, zones and memory plots (`profiling`), the Vulkan API through Streamline when asked (`AppConfig::streamline`, feature `dlss`) and the preferred GPU is NVIDIA's (#67), else the plain loader, the HDR output (`DisplayOutput`, D-022: HDR10 or scRGB on the display, or off-screen with a preview, #94; the calibration pages and MaxCLL and MaxFALL measured from the frames shown, #125), the settings and the developer console (D-069, `settings`, `console`: typed console variables with dotted names that the shell and each demo register, set from `forge.cfg`, `--set` and the console on the key under Esc, whose changes last for the run; Tab completion, a history kept between runs; `r.display_info` drives the overlay; a `shipping` build keeps only the variables that show information; the developer's switches have no key, `bind` puts a console line on one and `forge.cfg` keeps the owner's binds; the keys left are the game's, the camera's read by their place on the keyboard; sound in interactive runs, `Context::sound` with `snd.volume`, never in scripted ones (#318); a game's HUD of textured or solid quads and a magnifying lens after the frame (tinted, its rim darkened, the sun's glint where the game sets it), under the debug overlay (`Context::hud`, `Context::magnifier`, `app.hud`, #328); the game's menu on Esc over it (`menu`: resume, settings, quit, its own glyphs, which `Context::hud_text` lends to the games for their own text; a solo game held behind it by `Context::paused` and a zero `dt`, a networked one, `Demo::networked`, left running, #352); an interactive run's first frames drawn behind the loading screen (#342)); at exit the demo and the shell's resources drop, but the GPU device's own teardown is left to the process's end (#341: the driver took up to 1.9 s over it after a long run; validation runs and `FORGE_TEARDOWN=1` destroy it), and the process then ends at once without its libraries' unloading (`forge_gpu::end_process`, #431: the driver's and Streamline's threads, stopped mid-work, crashed one run in thirty after its clean exit); the quality presets (`r.preset`), the user's file (`settings/user.cfg`) and the first launch's choices (D-081; taken before the device is made, the tier without rays among them by the preset, D-111), the menu's settings screen (D-092, #377: graphics, display, and sound and controls pages, `menu::items`, applied live or kept for the next start, on a frosted glass over the window, `glass`; in two looks, `app.menu_theme`: Carbon, the default, `menu::carbon`, and the first one, `menu::base`; the display's settings followed each frame; a scripted run never reads or writes the user's file); `r.rays`, read at start: the device made with or without the GPU's ray queries (D-108's choice, the menu's "Ray tracing" row); the run's frames by GPU time in the exit log (`gpu frames:` median, 99th percentile, worst frame) |
| `tools/imgdiff` | built | pixel and perceptual (LDR- and HDR-ꟻLIP) comparison of captures (the golden-image check; exit code for CI) |
| `tools/credits` | built | the Rust crates in the build with version, licence, authors and repository (`docs/credits-crates.md`), from `cargo metadata`; `--check` in CI. The rest of the credits are in `CREDITS.md` |

## 3. Frame model

- **Main thread**: window events, input, orchestration; helps the pool while waiting.
- **Workers** (`PoolConfig::client()`: physical cores − 2): simulation, culling preparation,
  streaming decode, procedural generation at `Low` priority in ≤ 200 µs jobs.
- **Render thread**: one per frame slot at first (the main thread), later a dedicated
  submitter; pass bodies are the unit that workers will record in parallel.
- **The frame on the GPU is a render graph** (D-020): the shell imports the swapchain image
  into a `FrameGraph`, every renderer declares passes with the images and buffers it reads
  and writes (per mip level where it matters), and `RenderGraph::execute` derives every
  barrier and layout transition from the tracked state of each resource, lays out the
  frame's transient images (depth, HDR colour, motion vectors) and transient buffers (the
  culls' work lists, status words, visible-cluster lists and rejects, #78; their addresses
  taken in a pass body, valid from their first pass to their last) in one heap where
  lifetimes allow aliasing, records the passes in declaration order with a profiler zone
  each, and carries the final states into the next frame. A pass may ask for the async
  compute or the transfer queue (#77): the graph moves it up to just after its last conflict,
  splits the frame into batches (one submission each), and derives the timeline waits between
  queues from each resource's last writer and readers per queue, leaving out those its queue
  already made (#104). Persistent images
  (`GraphImage`: depth pyramids, FSR's histories) and buffers (`GraphBuffer`: indirect
  arguments, the probes' state, readbacks) keep their state between frames; resources a frame
  in flight may still use go through `Frames::destroy_later`. Nobody outside `forge-gpu`
  records a barrier.
- **Audio thread**: real-time priority, never touches the pool, communicates by lock-free
  queues.
- **Network thread**: `tokio` runtime for I/O only; packets are handed to the simulation
  (`forge_net::NetThread`: the simulation connects or serves through it, then sends and takes
  messages on its sessions without waiting).
- **GPU**: a graphics queue, and an async compute and a transfer queue when the device has
  them (#77, D-020; `FORGE_ASYNC=0` keeps everything on graphics). The city's sky tables and
  probe update run on the compute queue beside the geometry, its streamed page copies on the
  transfer queue. Outside the frames, staged uploads run on the transfer queue and acceleration
  structures are built on the compute queue (`Device::execute_transient_on`), so a worker that
  builds a scene while frames run (the planet's tiles, #220) doesn't queue between them.
  Resources shared by queues are `CONCURRENT` (render targets stay on
  graphics), so no ownership transfers. A frame ends on the graphics queue after every other
  batch; two frames in flight on timeline semaphores; the CPU never waits on a whole queue.
- **Pipelining**: simulation of frame N+1 overlaps rendering of frame N through an immutable
  frame packet (positions, transforms, visibility inputs) written by the simulation and read
  by the renderer.

## 4. Data model on the GPU

Every buffer carries a device address. A frame writes one small block (`Frame`) that holds
pointers to the scene tables (instances, clusters, vertices, materials, lights) and the
camera; shaders walk the scene from there. Textures and storage images sit in one global
update-after-bind set indexed by integer handles, so a later switch to descriptor heaps or
descriptor buffers is a back-end change. Layouts are `std430`, mirrored by `#[repr(C)]`
structs in Rust and checked by tests.

**Geometry reaches the screen through a visibility buffer** (issue #6, 2026-09-24). The
mesh passes rasterise only positions: the cluster cull (compute) appends every drawn cluster
to the frame's visible-cluster list (`(instance, cluster)`, in a fixed order, issue #5; sized to
the demand, issue #27), the mesh shader emits the cluster's triangles with `visible_slot << 7 | triangle` as the
per-primitive id (the fallback's vertex shader carries the slot, the primitive id gives the
triangle), and the fragment shader writes that id into an `R32_UINT` target next to the hardware
depth (`u32::MAX` = nothing drawn). A compute pass then shades once per pixel: it reads the
id, fetches the triangle's three vertices through the visible list, projects them with the
frame's jittered camera and reconstructs the attributes at the pixel centre from
**analytic perspective-correct barycentrics**: `b_i / w_i` is affine in screen space, so it
is rebuilt from its value at vertex 0 and its gradient, the sum gives `1 / w` at the pixel,
and `lambda_i = w · b_i / w_i`; the screen-space derivatives of `lambda`, needed for texture
LOD later, follow from the same gradients (`∂lambda_i/∂x = w · (∂(b_i/w_i)/∂x − lambda_i ·
∂(1/w)/∂x)`) with no `ddx`/`ddy`, no 2×2 quads and no helper lanes (Schied & Dachsbacher
2015; Hable 2021). The formula lives in `shaders/meshlet.slang` and, mirrored with a unit
test, in `forge_render::visibility`. Empty pixels are left to the sky pass (or filled with a
background colour). What this buys: shading cost independent of overdraw and triangle size,
one shading code path for the mesh-shader, software and fallback rasterisers, and the entry
point for material classification (D-007).

**Shading goes by material class** (issue #20, D-026). The D-007 record
(`forge_core::material`) has a render layer. Its GPU form is a 96-byte row of the material
table, and every instance names its row: its mesh's by default, or its own.

The resolve is three kinds of pass:
- **`shading/classify`**: a thread per pixel over 8×8 tiles. It writes the background into
  empty pixels and appends the tile to the list of every shading class the tile shows.
- **One indirect dispatch per class** (`shading/standard`, `shading/ice`): it shades only its
  own pixels in its own tiles, so each class compiles only its own code.
- **Textures without coordinates**: triplanar projection of the object-space position,
  weighted by the normal. `SampleGrad` takes the derivatives of that position, which follow
  from the analytic barycentric derivatives above. The mip check (`meshlets --mip-check`)
  compares its level choice with a fragment shader's.
- **Sections within a mesh** (issue #41, D-027): a triangle's section offsets its instance's
  row, so a building's windows are glass and its facade brick. Clusters hold up to two
  sections, sorted, the split in the cluster record.
- **Shadows by ray query** (issue #45, D-029): the resolve's `_rt` variants trace one ray per
  sun-facing pixel against a TLAS over the scene's instances, whose BLASes are cuts of the
  meshes' DAGs. The city and the ballad (#46) build theirs once at start.
  In the city the rays aim within the sun's disc, and TAA averages them into soft shadows
  (#54). With NVIDIA's NRD installed (D-049, #172), `shadow/trace` traces them before the
  resolve instead, closest hit, and SIGMA (`forge_gpu::nrd`, loaded at run time, never in git)
  denoises them over a 1° disc; the resolve reads the result. Without NRD, AMD's FidelityFX
  shadow denoiser, ported to Slang (`shaders/ffx_shadows.slang`, #173), takes SIGMA's place
  behind the same `SunShadowDenoiser`; its trace stops at the first hit.
- **Sky light and its occlusion** (issues #47, #48; D-023's note, D-030): under a sky, a
  surface also takes the sky's irradiance for its normal (nine SH coefficients a frame,
  from the sky-view table), scaled by GTAO computed from the depth before the resolve.
  It also reflects the sky: Schlick's Fresnel over the sky-view table in the mirror
  direction (issue #49, D-031), and on the smooth rows the city itself: a mirror ray against
  the TLAS, the hit shaded from the BLAS cut kept on the GPU (issue #50). The rays' light keeps
  a history of its own, reprojected through the reflection's virtual point, so TAA's jitter no
  longer makes the glass shimmer (`forge_render::ReflectionHistory`, issue #176, D-050).
  A row's reflectance (F0, issue #56) sets how much it mirrors: coated glass 0.3.
- **Diffuse light from probes** (issue #53, D-036): in the city, cascades of DDGI probes
  around the camera, traced by ray queries every frame (the sun through a shadow ray, the
  probes' own light for one more bounce, the sky-view table for misses), replace the sky's
  irradiance on the diffuse side. They bring the street's occlusion and the city's bounce
  light; beyond them the sky's irradiance takes over, and GTAO still marks the contacts.
  **Their start** (#171): the first update after a reset lights its rays' hits by the sun
  alone, since no probe has measured anything yet and a hit would otherwise borrow the open
  sky's light, far too bright indoors. A young probe, in its first eight updates, keeps a
  quarter of its maps per update, not the settled 0.97, so the bounces settle within ten
  frames. The automatic exposure snaps to its first ten readings while they do.
- **Ground in layers** (issue #42, D-028): a `layered` row names a layer map, a byte a texel,
  and each layer is the standard row after it; the layered pass blends the two heaviest
  layers around each pixel. A row's contour (`RenderLayer::contour`, #106) draws one layer by
  the ground's height under the pixel instead of the map's texels: the island's sand under
  2.5 m.
- **Decals in the resolve** (#304, D-074, `forge_render::decals`): boxes in the scene's frame
  that colour what stands inside them, applied by the standard, UV-mapped and layered classes
  between the row's surface and its lighting. A pixel finds its decals in a world grid of 4 m
  columns built once on the CPU (an open-addressed hash of the non-empty columns, each list in
  painter's order, 16 at most); the texture's gradients are the box's axes dotted with the
  resolve's analytic derivatives (`SampleGrad`, no halo at depth edges). A kind is one
  premultiplied RGBA texture, clamped (a stamp) or repeating along `u` (a strip), fading out
  towards the box's faces and on the surfaces that do not face its axis. The city plan's kit
  walls carry a grime strip at their feet, its paving stains and cracks. A row decal masks a
  material row in instead of a colour (the layered class only, D-074).

**Dense clusters go to a software rasteriser** (issue #3). The cluster cull marks a cluster
dense when it is in front of the near plane, under 64 pixels across and has fewer than two
pixels of its bounding sphere's screen rectangle per triangle: there the hardware's fixed
cost per primitive dominates. In both passes (since #30, so that occlusion changes no pixel),
when the renderer runs it, those clusters go to a second raster list instead of the hardware's: a compute workgroup per cluster
transforms and snaps its vertices exactly as the fixed-function stages do (perspective
division, the viewport, round-to-nearest-even to 1/256 pixel), then a thread per triangle
culls back faces, walks the pixel centres of its bounding box with 32-bit edge functions and
the top-left rule, interpolates the depth linearly in screen space and keeps
`depth << 32 | id` with a 64-bit atomic maximum, only where it beats the hardware's pixel of
that pass (nearer, or at equal depth the larger id: the hardware's depth test keeps the last
drawn and it draws in id order, so every path resolves ties alike). A merge (an indirect
draw: a rectangle per software cluster, or one full-screen triangle when they are many, #32;
empty when no cluster went to software) writes those samples into the
visibility buffer and the depth and clears them; everything after the draw, from the depth
pyramid to TAA, sees one image. The renderer runs it (`SwRaster::Auto`) when the recent
frames held 1.5 M dense triangles or more, until they fall below 0.75 M: the raster pass and
the merge cost about 0.02 ms, which a million dense triangles repay. It needs 64-bit buffer
atomics; without them every cluster is drawn in hardware.

**Cut-out and double-sided rows take a raster of their own** (#171, as Nanite bins its masked
materials). A cluster whose two sections' rows include one (`MATERIAL_FLAG_MASKED`,
`MATERIAL_FLAG_DOUBLE_SIDED`; found at cull time, so cooking knows nothing of materials) is
never cone-culled and never goes to the software rasteriser. Each hardware pass draws its list
twice:
- The usual pipeline skips such clusters: the mesh shader emits no triangle for them, and
  the fallback's vertex shader collapses theirs.
- A second pipeline with no face culling draws only them, the UVs interpolated. Its fragment
  shader discards a single-sided row's back faces and a cut-out row's texels whose base colour
  alpha falls under the row's cutoff.
- A row may grow fuller as it draws smaller (`UvMapping::fuller_far`, D-116: the leaves as
  shoots): in the camera's raster its alpha is scaled by the mip level its map is read at, up to
  twice, so leaves a pixel or two across close the gaps an upscaler's jitter turned into
  shimmer. The rays and the shadow rings' raster meet it as cut; `r.cutouts.fuller 0` draws it
  as cut.

The other clusters keep a fragment shader without `discard`, and with it the early depth test.
A scene without such rows records no second draw. The rays meet the same surface:
- With such rows, queries run with `FORCE_NON_OPAQUE`, and their loops keep a candidate unless
  its row is cut out there. That reads the alpha at the cut's UVs (`RtScene::uvs`), as an
  any-hit shader would.
- A double-sided row's back is a front for the probes, not the inside of anything.
- The resolve turns a double-sided row's normal towards the viewer.

**Colour is physical and pre-exposed** (issue #7, D-022). Lights carry photometric units
(the sun in lux, its disc in cd/m² from its solid angle) and every pass writes luminance
multiplied by the frame's exposure, so the HDR targets stay near 1 in fp16 whatever the
scene. The exposure is an EV100: fixed, or automatic from a 256-bin log-luminance histogram
of the finished HDR image (`exposure/luminance histogram`: clear, count in shared then
device-local memory, copy 1 KB to a cached per-slot readback, `HostRead`), read two frames
later and followed on the CPU with separate speeds up and down. Temporal passes rescale
their history by the exposure ratio. The display transform is chosen at run time from
`tonemap.slang` (AgX, ACES fit, Khronos PBR Neutral, and ACES 2.0's output transform through
a baked 65³ table, #76, with the per-pixel transform as its reference) and applied where the last HDR pass
writes the display image (the display pass, after DLSS or FSR, or on the frame as drawn with
the anti-aliasing off); nothing upstream knows which curve is on screen. Bloom (issue #44) is a half-size
downsample/upsample chain of the same pre-exposed image, blended into the displayed image
before the curve; the upscalers' histories never see it.

**Atmospheres belong to planets** (issue #8, D-023). A planet's air is two tables built by
compute passes when it changes (transmittance, multiple scattering; Hillaire 2020) and a
per-pixel march through the shell for views from space, in the same pre-exposed units:
the ground is lit through the air, and the stars and the sun seen through it are dimmed
and reddened by its transmittance. Empty space has no medium. Cameras inside an atmosphere
(issue #43) add a sky-view table around the camera, an aerial-perspective volume to 8 km, and
a compose pass that draws the sky and the sun behind the scene and hazes the scene by distance;
the sunlight on the scene takes the sun's colour through the air. The haze starts 100 m from
the camera (#171). The volume lights its air by the open sky and the sun, unshadowed, so the
air of an arcade read as fog under an exposure metered on its shade.

**The night is the same machinery with the Moon as the key** (D-046, #164, `forge_render::night`).
With a time of day (`--day`, `--time-of-day`), the renderer's sun fields carry the key light:
the sun, then once it is 3° under the horizon the Moon, at its measured illuminance, so its
shadows are traced and the probes see it as they saw the sun. The sky's tables are stored per
unit of a reference illuminance that follows the scene's light (128 klux at noon, a few tenths
of a lux under the Moon), so they keep fp16's precision at night; each light is weighed against
it, the sun's twilight being the second light under the Moon. The sky-view table runs round
the whole circle of azimuth for the two lights. The compose adds the Moon's disc (lit by phase),
stars binned on a cube of cells round the sky (procedural, or a catalogue's), the Milky Way and
airglow. The exposure is held a few stops under the eye's adaptation at night, and the display
pass fades colours and tints them blue as the rods take over (the Purkinje shift).

**The resolve is DLSS or FSR** (issue #8, D-024, D-070). The scene is drawn jittered into a
pre-exposed HDR target either way, and the motion vectors (UV offsets from depth and the two
cameras) are their own pass (`Taa`, which keeps only the jitter, the reprojection and that
pass). At the size it is shown the jitter visits four positions, a rotated grid's (D-116: a
still image repeats with the jitter's cycle under either, and its leaf edges shimmer half as
much over four positions as over Halton's eight); an upscaler's cycle is eight of Halton's per
shown pixel a drawn one covers. DLSS (the `dlss` feature, on by default, on an RTX GPU, the Vulkan API through
Streamline's interposer) draws the scene at its input size and upscales into an HDR image at the
output size. DLAA is the default of every run where it runs, scripted runs and their captures
included (D-070): its images repeat to the bit since #277 and #281, and a new driver or DLSS DLL
is a re-baseline (`tools/verify.sh --rebaseline`). The display pass then applies the curve and
bloom; with the anti-aliasing off it shows the frame as drawn, without jitter.
- **FSR 3.1** (`forge_render::FsrUpscaler`, `--set r.aa=fsr`) is AMD's upscaler on any GPU, the
  default wherever DLSS does not run. It replaced Forge's own TAA, whose resolve and RCAS
  sharpening were removed (D-070).
  - **Shaders:** AMD's own headers (FidelityFX SDK v1.1.4, MIT) in `shaders/third-party/fidelityfx/`,
    reached through Forge's bridge (`shaders/fsr_bridge.slang`). Its eight passes are graph
    passes like any other.
  - **Forge's one change:** the history is clamped to a min/max box (`docs/research/fsr-3-1.md`).
  - **A second FSR** anti-aliases the scene behind the tank's water before the water bends it
    (#156), its passes under "liquid/scene FSR".
  - **Its upscaling modes** (`FsrMode`, `r.fsr.mode`) draw 1.5 to 3 times smaller, in the
    ballad and the galleries as DLSS's do (#377: the scene at the upscaler's input size, the
    bloom, the local exposure and the display at the window's).
  - **AMD's RCAS sharpens its image** (`r.fsr.sharpen`, on at 0.5). Forge's bridge runs RCAS
    in [0, 1] through AMD's reversible tone map and a square root, as RCAS expects a display
    signal.
- **AMD's FSR through its DLLs** (`forge_render::FfxUpscaler` over `forge_gpu::ffx`, the `ffx`
  feature, D-082): wherever the system has the FSR SDK 2.4.0's signed DLLs (`FORGE_FFX_DIR`,
  beside the executable, or the git-ignored `fsr-sdk/`), `r.aa=fsr` takes them in place of
  Forge's FSR 3.1 on any GPU (`--fsr-amd auto`, the default): FSR 4 where they offer it, else
  their FSR 3.1.6. One graph pass, "temporal/FSR (AMD)", declares the frame's images; the DLLs
  record their own passes and barriers inside it, as Streamline does for DLSS. `--fsr-amd on`
  warns where the system hasn't them, `off` keeps Forge's FSR 3.1 (the FSR captures pin it).
- **Drawn smaller for either upscaler,** the resolve keeps the textures' detail at the output's
  size: `MeshletRenderer::texture_lod_bias`, log2(render / output), scales the UV derivatives.

The DLSS pass
is a graph pass like any other: it declares every image it hands to Streamline, and its
output with a `Custom` access, because NGX clears it at the transfer stage before writing it.
It takes no reactive mask: the frame's mask (the spray's, the particles', the tank's water's)
went to it as Streamline's bias-towards-the-current-colour hint from 2026-10-25 to 2026-10-29,
until NVIDIA's guide (section 3.15) showed that only the old Preset F reads it and that it is not
to be given to the current models (#360). FSR still reads the mask; for DLSS, what it cannot
follow needs its own motion vectors.

## 5. Conventions

- Units: SI; light in photometric units (lux, cd/m²), colour targets pre-exposed (D-022).
  Axes: right-handed, +Y up, −Z forward. Vulkan's Y-down framebuffer is handled
  by a negative viewport height; clip depth is reversed.
- `unsafe` is forbidden at the crate root except in `forge-task` (scoped lifetimes) and
  `forge-gpu` (Vulkan); every block carries a `SAFETY:` comment, enforced by lints.
- Deterministic crates deny platform float functions (clippy `disallowed-methods`, coming
  with `forge-sim`).
- Shaders: Slang only, one file per pipeline family, `-matrix-layout-column-major`, cached
  under `cache/shaders/` by a hash of each file and the files it imports (#209).
- Every demo takes `--frames N` and `--capture file.png` so it can run headless in CI and
  produce golden images.
- Secrets never enter the repository (`.env`, `server-auth.md` are ignored).

## 6. Machines and services

- Dev PC: Ryzen 7 9800X3D, 61 GB, RTX 5070 Ti (Blackwell, 16 GB), Windows 11, Vulkan 1.4
  driver 621.01, Vulkan SDK 1.4.363 (Slang 2026.17), shaders compiled by Slang 2026.20
  through `FORGE_SLANGC` (2026-10-29).
- Server PC: RTX 3080, 8 threads, `192.168.1.14` (Windows now, Linux later).
- Raspberry Pi 5 at `192.168.1.80`: MongoDB (32017) and RabbitMQ (32672) for persistence and
  asynchronous events only, never on the tick path. Credentials stay in the ignored
  `server-auth.md` of the previous projects.
