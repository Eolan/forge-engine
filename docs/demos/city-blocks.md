# Demo: city-blocks

The Phase 1 closing demo (issue #13): a 16 km² procedural terrain patch holding a million
GPU-placed instances of twenty props of 0.5–3 M triangles each, flown at 300 m/s with
streaming on, 120 fps at 1440p on the RTX 5070 Ti. It is built in steps:

| Step | Issue | State |
|---|---|---|
| The meshlet renderer at a million instances | #33 | ✅ 197 MiB for 980 k instances (`docs/demos/meshlets.md`) |
| Twenty props, cooked once and cached on disk | #34 | ✅ the prop gallery (`--gallery`) |
| Terrain patch and GPU placement | #35 | ✅ the city, a million instances |
| Culling at a million instances | #37 | ✅ far instances' roots 32 to an item: the city in 1.06 ms instead of 4.90 |
| Streaming of cluster pages | #36 | ✅ 128 KiB pages from the cache files; the flight at 300 m/s in a 48 MiB pool, no holes |
| The flight, 1440p, numbers | #13 | ✅ the flight at 300 m/s at 1440p: worst frame 2.6 ms (385 fps) on the 5070 Ti |
| The RTX 3080 at 1440p, 60 fps | #39 | ✅ the flight 7.4–7.6 ms of GPU, p99 frame 9.2 ms; 8.3 ms through the fallback |
| Materials: brick, plaster, concrete, glass, grass, rock | #20 | ✅ a row per prop, textured, 1.79 ms for the 1440p flight |
| Windows of glass: material sections within a mesh | #41 | ✅ two sections per building through the DAG |
| Streets, sidewalks, plazas: terrain layers | #42 | ✅ a layer map from the city's grid, 0.031 ms |
| The sky from the ground: sky-view table, aerial perspective, the sun | #43 | ✅ 0.05 ms for the three passes |
| Bloom | #44 | ✅ 0.04 ms at 900p |
| The sun's shadows by ray query | #45 | ✅ a BLAS per prop from its DAG, a TLAS over the million instances |
| Sky light: the sky's irradiance on the shaded sides | #47 | ✅ nine SH coefficients a frame, 0.016 ms |
| Ambient occlusion of the sky's light (GTAO) | #48 | ✅ 0.13 ms at 900p, 0.25 ms at 1440p |
| The sky's reflection: glass and grazing surfaces (Fresnel) | #49 | ✅ 0.03 ms at 1440p |
| The city in the glass: mirror rays against the TLAS | #50 | ✅ 0.17 ms at 1440p |
| Soft shadows: the sun's disc over TAA's jitter | #54 | ✅ 0.02 ms at 1440p |
| Coated glass: a reflectance per row, the towers as curtain walls | #56 | ✅ no cost |
| A day over the city: the sun crosses the sky, the exposure follows | #57 | ✅ `--day S`, 0.016 ms of metering |
| Light from the street: probes updated by ray queries (DDGI) | #53 | ✅ five cascades around the camera, 0.77 ms at 900p, 1.05 ms at 1440p |
| The sky's reflection dimmed in the streets by the probes | #68 | ✅ 0.11 ms at 1440p |
| The sky's tables and the probes on the async compute queue, beside the geometry | #77 | ✅ 0.05–0.11 ms off the frame |
| Pass 2's cluster cull over pass 1's rejects only | #92 | ✅ 0.14–0.27 ms off the frame (`docs/demos/meshlets.md`) |

Where it stands (2026-09-25): the flight at 300 m/s at 1440p takes 3.38 ms of GPU with
everything on, its p99 frame 3.8 ms (2.6 ms without the probes); the south view 1.96 ms at
1600 × 900.

```
cargo run --release -p city-blocks
```

Keys: the camera moves with the keys at W, A, S, D (Z, Q, S, D on AZERTY), Q and E down and up
(A and E on AZERTY), Shift and Ctrl faster, the right mouse to look. The rest is set from the
console (the key under Esc; [console.md](console.md) lists the settings and the keys they had
before D-069's key map, 2026-10-17): `r.lod` cluster LOD, `r.show.lod` LOD colours,
`r.show.meshlets` cluster colours, `r.cull.occlusion` occlusion, `r.sw_raster` the software
rasteriser (auto, on, off), `r.show.raster` what it drew, `r.lod.error` the LOD threshold,
`r.aa` anti-aliasing (DLAA where it runs, else AMD's FSR 3.1 (D-070), or off:
`--no-dlaa` for FSR where DLAA runs, `--no-taa` for none; TAA and its sharpening, `--rcas`,
`--no-rcas` and `--taa-catmull-rom`, were removed by D-070; `r.aa dlss` with `r.dlss.mode`, or
`r.aa fsr` with `r.fsr.mode`, draws the scene smaller and upscales it, #377), `r.bloom`
bloom (`--bloom S`, 0.04), `r.shadows` shadows, `r.sky_light` sky light, `r.ao` ambient
occlusion, `r.show.ao` its view, `r.reflections.sky` sky reflections, `r.reflections.rays`
mirror rays in the glass and the water, `r.sun.disc` soft or hard shadows, `r.probes` the
probes' light, `r.show.gi` that light alone, `r.show.probes` what the probes lighting each
surface did at their last update (1 their state: red young or reset, green settled, blue a
settled one whose update lowered what it keeps; 2 and 3 how much it changed their irradiance or
their distances, black 0.01 % to red 10 %), `r.show.wireframe` wireframe, `r.tonemap` tone
curve, `r.sky.real` the real night sky (`--real-sky`, D-046); `camera.where` logs the view as
`--view` takes it (to start a run where something was seen). `scene.what` names what the centre
of the picture shows, or the pixel `scene.what x y` gives (#409): the instance, its mesh, its
material row and detail level, how far it is and where, and the scene's own name for it when it
has one. The answer comes a few frames later, in the console and the log, and four ticks mark
the pixel for two seconds. It reads the visibility buffer: decals, glass, holograms, particles
and water are drawn over it, so such a pixel names the surface behind.

Options:
- `--gallery` shows the twenty props side by side instead of the city.
- `--focus NAME` frames one prop of the gallery (`fountain`, `tower-wide`, …).
- `--instances N` sets how many instances are placed (1 000 000; 60 000 rocks on the island,
  300 000 with `--no-rock-sites`).
- `--recook` cooks every prop and the terrain again.
- `--orbit` gives a scripted camera; `--fly` flies a loop at 300 m/s, 140 m up, over the
  city's edge and the hills (in real time; `--fixed-step` advances 1/60 s a frame instead);
  `--dolly M` glides straight ahead from the start view at M m/s, a steady approach for
  measuring LOD pops (#131).
- `--what x,y[,x,y…]` names what up to eight pixels of the picture show at frame
  `--capture-frame` (`scene.what`, #409), in the log two frames later: the run must last that
  long (`--frames` at least `--capture-frame` + 3, or it says so).
- `--capture-every N` also writes every N-th frame beside `--capture`'s path
  (`<stem>-NNNNN.png`): a sequence for `imgdiff --then`.
- `--stone-normals K` weighs the island's stones' normals when they are cooked, per metre of
  their size (2; 0 by their geometry alone, #131).
- `--stream-pool MIB` sets the pool the cluster pages stream through (512; 0 keeps every
  page resident, read once at start), `--stream-upload MIB` the most uploaded per frame (8).
- `--no-shadows` draws without the sun's ray-traced shadows (`r.shadows`).
- `--no-sky-light` lights the shaded sides with the ballad's constant fill instead of the sky
  (`r.sky_light`).
- `--no-ao` leaves the sky's light unoccluded (`r.ao`), `--ao-radius M`
  sets how far an occluder reaches (1.5 m; under D-088's traced bounce `r.ao.contact`, 0.6 m, the
  contacts its denoiser blurs), `--show-ao` shows the occlusion in grey (`r.show.ao`).
  `r.ao.thin` is XeGTAO's thin occluder compensation, off (D-030's amendment of 2026-12-13).
  `r.ao.thin_materials` (on) leaves the thin occluders' pixels (`RenderLayer::thin_occluder`, the
  village's railings) out of the occlusion's depth (D-117).
- `--no-probes` lights the shaded sides with the open sky's light instead of the probes'
  (`r.probes`), `--show-gi` shows that light alone on white surfaces (`r.show.gi`),
  `--probe-rays N` sets the rays per probe (128), `--probe-cascades N` the cascades (5) and
  `--probe-cadence N` how many frames a settled probe waits between updates (1 since
  2026-10-16; 2 from #103 until then, see below). In a scene that knows its rooms (the
  village's houses, D-068), `--show-regions` tints each surface by the region whose probes
  light it, red where it fell back to every probe, and `--no-regions` leaves the rooms out:
  every probe lights every surface, as before the regions (their A/B, #291).
  `--probe-drift X,Z` moves the cascades away from a still camera at that velocity (m/s): they
  scroll as a walk scrolls them and take new probes at their leading faces while the view keeps
  still, so with `--show-gi` and `--capture-every` whatever the image does is the probes'
  doing. In the village (2026-10-22), drifting at 1.4 m/s towards a house's facade and towards
  its open street door for 7.8 m, no capture's luma jumped by more than a level beyond the
  still view's; the doorway's inside brightened smoothly (10 → 21) as the finer cascades took
  it. A third value, `X,Z,T`, stops them after T seconds, where they stay: a room lit by the
  coarser cascades alone, settled (#353 compares a village room lit by the 2 m cascade with the
  1 m one so). `--probe-bias N,V` sets where a surface's point is looked up among the probes: those
  shares of its normal and of the way to the viewer (`ProbeParams::sample_bias`, 0.2,0.8 by
  default, the 2021 paper's); `1,0` keeps the point still as the camera moves (#351).
  `--probe-counts X,Y,Z` sets every cascade's probes along each axis (24,12,24; each even). Wider
  cascades reach farther from the camera, at a cost (#353). Village, 18:00, `FORGE_ASYNC=0`, frame
  ms at 24 → 32 → 40 across the ground: green 4.82 → 5.70 → 6.72, forest 5.84 → 6.91 → 8.10, main
  street 5.23 → 6.12 → 7.01, the hall 5.49 → 6.33 → 7.27. The probe rays and the blend grow with the
  probes.
  `--probe-finest X,Y,Z` widens the finest cascade alone (`ProbeParams::finest_counts`): a long room
  stays in the room-sized cascade. The atlases' rows are then as wide as its x × y, and the other
  cascades leave the rest of theirs unused. With the village's 24,12,24, the frame grows +0.21 to
  +0.32 ms at 32,12,32 (reach 14.5 m) and +0.53 to +0.86 ms at 40,12,40 (18.5 m). Serial, green,
  forest, main street and hall. It moves a far wall's cascade change farther, not away (#353).
  In a scene that gives rooms (the village), each room near the camera has a probe grid of its
  own (D-078, `ProbeParams::rooms`), so a room's light no longer changes with the cascade that
  reaches it (#353's drift test: 0.5 sRGB levels against 23). `--no-probe-rooms` lights the rooms
  with the cascades as before; `--probe-rooms=R` sets their reach (20 m, as far as the pool of
  4,096 probes allows; a scene sets its own in `Look::probe_room_grids`), `--probe-room-spacing=A,U` the probes' spacing across and up (1,1), and `--probe-room-rays N` their rays a frame (the cascades'; 64 against 128 saves 0.09–0.13 ms in the village but settles a room's light up to 4 levels apart).
  The frame-120 log line `room probe grids` gives their count, probes and how many have faded in,
  and `probes lighting something` the cascades' probes `retired` in their rooms.
- `--no-reflections` draws without the sky's reflection (`r.reflections.sky`).
- `--no-ray-reflections` reflects only the sky in the glass and the water (`r.reflections.rays`).
- `--no-reflection-history` leaves the glass's mirror rays to TAA alone, without their history (#176).
- `--hard-shadows` aims every shadow ray at the sun's centre (`r.sun.disc`).
- `--day S` runs a day in S seconds, sunrise to sunset and again, with automatic exposure.
- `--view x,y,z,yaw,pitch` starts the camera there (metres, then degrees; yaw 0 looks north,
  along −z), e.g. `--view=-8,1.7,1135,-50,10` in a street.
- `--origin M` moves the city M metres from the world's origin along every axis, the camera
  with it: the far-origin check (issue #93, below).
- `--sun-elevation DEG` sets the sun over the horizon (63.4 over the city, 30 over the island; at low suns `--ev100 13` or so keeps the exposure).
- `--width W --height H` sets the window (1600 × 900; `--width 2560 --height 1440` for the
  target); `--no-taa` draws without TAA.
- `--no-lod`, `--no-occlusion`, `--lod-error PX`, `--sw-raster auto|on|off`,
  `--instance-occlusion auto|on|off`, `--no-instance-cells` (cull the instances one by
  one, not by cells of 64, #38), `--show-culled` (what culling rejected drawn in red),
  `--sw-raster-area PX`, `--ev100 EV`, `--tonemap agx|agx-punchy|aces|neutral|aces2|aces2-analytic`, `--ssaa` (2 × 2 supersampling for screenshots, D-045), `--force-fallback`,
  `--frames N`, `--capture file.png`, `--capture-frame N`.

## The probes' cadence (issue #103, 2026-09-30)

A probe that has settled (its first eight updates are over, and it no longer moves) updates
every other frame, on its turn. Its turn follows its slot in the cascade (x + y + z), so
neighbours alternate and a probe keeps its turn while the cascade scrolls. New and young
probes update every frame, so the planes the camera brings in converge as fast as before.
- **The same response time:** a settled probe's update keeps the hysteresis squared
  (0.97² ≈ 0.94), so a change of light settles in the same time.
- **The same directions:** a rotation of the rays lasts one round of turns, so every probe
  still meets all eight rotations of the jitter's cycle (now 16 frames long).
- **Cost:** the south view goes 2.03 → 1.81 ms, the 1440p south view 3.46 → 3.23 ms, and the
  orbit and the flight 0.08–0.10 ms less (`docs/PROFILE.md`).
- **Stability:** the south view's slow change goes 0.18 → 0.21 % and the street view's
  0.027 → 0.031 %.
- **The look:** it moves by an ꟻLIP mean of 0.006 at frame 600, and 0.005–0.006 in the
  fixed-step flight, so there is no lag to see at speed.
- **Other settings:** `--probe-cadence 1` gives the previous build's pixels; 4 saves another
  0.1 ms for a slow change of 0.24 %.
- **The default went back to 1 on 2026-10-16.** In the city sandbox, standing still with the
  crowd about under DLAA, a facade re-lit with no one in front of it: consecutive captures ten
  frames apart differed on 1.2 % of their pixels once in ten, against 0.4 % at cadence 1 and
  0.35 % with no probes at all, while the shadow denoiser and the reflections changed nothing
  (the owner's "shadow recalculation while just staying in place"). A settled probe's update
  at cadence 2 is a bigger step less often (`hysteresis²`), and a passer-by changing its rays'
  hits shows as a step on the walls it lights. Cadence 1 costs 0.18 ms on that view (2.65 →
  2.83 ms, the rays 0.56 → 0.78 and the blend 0.45 → 0.63). The step at a cadence over 1 is
  the thing to smooth if the 0.2 ms matters again.

## A large change settles fast (issue #336, 2026-10-21)

A door opened on a windowless room took about 4 s to light it (a game's playtest, at a fixed
EV 6): the hysteresis of 0.97 alone takes 1.7 s, and a doorway's chain of probes, each waiting
on the next, stacks the lag. As DDGI does, a settled probe whose measured light differs from its
maps' by a large share (the means of its irradiance texels' luminance, against the brighter of
the two) now keeps less of them for that update: none of the change below 30 %, down to a
hysteresis of 0.5 from 80 % on (`probe_update.slang`, `CHANGE_START`, `CHANGE_FULL`). The noise
of a settled probe's mean over its rays, and a passer-by blocking a few of them, stay under the
start, so a still view keeps its pixels; young probes keep their own, lower hysteresis.

Under a game's dense forest (2026-10-22), the noise did not stay under it: the foliage near a
still camera flickered, 7 to 55 % of the pixels moving between captures 10 frames apart, gone
without the probes. Each of the rays' eight rotations meets the sky through other gaps between
the leaves, and the rotations' means parted by more than 30 % with nothing changed, so the probes
kept half their maps and followed the rotations' 8-frame cycle. A change now counts only past
`CHANGE_NOISE` (2) standard errors of the update's mean, the rays' luminance spread over √n, a
texel taking about a quarter of them. In the village's forest with 64 rays a probe (the flicker
the default 256 rays hide), a still camera's changes went from 0.004–0.09 % of the pixels,
repeating every 40 frames, to 0.001–0.003 %, as with 256 rays. A probe's change below 30 % is
untouched, so calm views keep their pixels, and the lamps of a block switched off and on at
midnight (`FORGE_CELL_RECORD=toggle`) settle as fast as before (0.83 % of the pixels off when
they come back, 0.07 % 70 frames later, both ways).

The game's doorway then settled slower (the same day): a shut room's light, once its door opened,
took about 5 s where it took 2 s. Its probes saw a few bright rays through the doorway among dark
ones, as under a crown, and the noise test held the change back; one update can't tell the two
apart, but the rotations repeat every 8 frames with the jitter, so over a probe's last 8 updates
their noise sums to about nothing while a door's light keeps its sign. The mean of those updates'
gaps (each a share of the brighter, kept in the alpha of the probe's first irradiance texels,
which nothing samples) now counts as a change too (`DRIFT_UPDATES`), on a ramp of its own from
10 to 40 %: on the 30 % start the game's room took 60 % of its light at once, then tailed off for
4 s, where single updates had crossed the start on their noise. The forest's flicker stays
where the noise test put it (64 rays: 0.0024–0.0032 % and 0.0016–0.0031 %), and the midnight
lamps settle as before. A first try, a decaying sum of the gaps in standard errors, brought the
flicker back (0.04–0.09 %): within the 8-frame cycle the rotations' noise runs the same way for
several updates.

The 10 % start then let the flicker partly back where the rotations don't cancel: the game's
camera inside a dense crown, its probes' gaps large and of either sign, flickered on 2.6–3.5 % of
its pixels against 0.3–1.1 % (the door's light came in about 2.5 s). The mean now counts only as
far as it stands clear of the 8 gaps' own spread, 2.5 to 4 standard errors (a t-test,
`DRIFT_SURE_START`, `DRIFT_SURE_FULL`): leaf noise spreads far wider than its mean, a door's gaps
share their sign. In the village, a camera inside a crown with 64 rays changed on spikes of
0.0054 % with the 10 % start alone and holds 0.0006–0.0008 % with the test, as before it.

## Specks on walls in shade (issue #102, 2026-09-30)

Walls facing away from the sun showed bright specks at the rims of their normal map's bumps,
in the sun's colour. They sparkled as TAA's jitter moved the samples (the owner's capture:
plaster, close up).

**Cause.** `sun_shadow` returned 1, unshadowed, for a surface whose own normal faces away from
the sun, since the sun would not light it anyway. The shading bends the normal by the normal
map, though, so a bump tilted towards the sun got full, unshadowed sunlight. It now returns 0:
the surface's own geometry shades it.

**Effect.**
- On the close view `--stream-pool 0 --view 6,9,1138,-90,8`, the specks are gone. Consecutive
  frames of the still camera differ in 8 880 px instead of 17 597. What's left moving is the
  bricks' mortar, the towers' windows and the shadows' penumbrae, which TAA averages.
- The batch against the build before:
  - the ballad: 1 609–3 419 px, single pixels on the rocks' dark sides (ꟻLIP mean at most 0.0026,
    peak 0.41);
  - the city: 456–522 px (mean at most 0.0014);
  - the gallery and the island: under 10 px;
  - the A/B harness and mesh against fallback: 0 px.

![The plaster wall in shade before and after, and the pixels that changed](images/city-wall-specks.png)

## Far from the origin (issue #93, 2026-09-25)

The first step of Phase 2's large-world coordinates: measure what today's renderer does when
the scene is far from the world's origin, before deciding D-004's amendment (the GPU instance
table in integer cells, `docs/DECISIONS.md`). `--origin M` moves the city M metres along every
axis, and with it everything that defines the scene: the terrain's transform, the placed
instances (`place_main` adds the offset to each position; the ground is still sampled in the
city's own frame), the camera (its start, `--view`, `--orbit`, `--fly`), the mapping of the
camera onto the planet for the sky, and the frame of the Morton order. It does not touch what
the renderer does with positions: the instance table stays world-space `f32`, and the view
matrix, `view_proj`, `Frame::camera_pos` in the culls and the LOD, the cells' spheres (#38),
the TLAS's `f32` instance transforms (the shadows and the mirror rays), the probes' positions
and the sky's ray reconstruction from `inv_view_proj` all see the large coordinates. A renderer
without a precision limit would draw the same image at every offset; each of those places is
one the amendment has to reach, and the captures show their sum. The log prints the offset and
the spacing of an `f32` position at the terrain's far edge (0.12 mm at the origin, 1 m at
10⁷ m).

**Predicted** (`forge_render::precision`; `cargo test -p forge-render precision -- --nocapture`
prints the table): the south view at 1440p, objects 2 m to 1 km in front of the camera, the
demos' own arithmetic in `f32` (the placement's rounded translation, `FlyCamera::view`'s
inverse, the shader's `view_proj × (model × vertex)`) against the same geometry in `f64`. The
last column is the proposal: an integer cell of 1 km and an `f32` offset inside it, the cell
difference taken in integers.

| Offset | `f32` spacing | Today, 2 m away | 10 m | 100 m | 1 km | Depth, 2 m away | Cells of 1 km |
|---|---|---|---|---|---|---|---|
| 0 | 0.12 mm | 0.03 px | 0.004 px | 0.000 px | 0.000 px | 0.008 % | 0.002 px |
| 10⁴ m | 0.98 mm | 0.54 px | 0.08 px | 0.007 px | 0.001 px | 0.05 % | 0.013 px |
| 10⁵ m | 7.8 mm | 9.1 px | 2.1 px | 0.13 px | 0.02 px | 0.4 % | 0.013 px |
| 10⁶ m | 6.25 cm | 45 px | 10.4 px | 0.88 px | 0.13 px | 4.2 % | 0.013 px |
| 10⁷ m | 1 m | 800 px | 160 px | 21 px | 1.8 px | 18 % | 0.013 px |

In metres, the worst error of a vertex's position relative to the camera: 0.16 mm, 1.5 mm,
15 mm, 0.17 m and 2.5 m; the cells 0.04–0.08 mm at every offset. Today's error is two to three
spacings of the offset, not half of one: the rounding of the instance's and the camera's
positions accounts for half a spacing each, the rest is `FlyCamera::view`'s 4 × 4 inverse and
`view_proj × world`, which take a small difference of two numbers the offset's size. So at
10 km what is 2 m from the camera is half a pixel off and what is 10 m away a tenth; at 100 km
the nearest lamp posts shimmer by two pixels; at 1 000 km the near walls are off by tens of
pixels and their depth by 4 %, so nearby surfaces sort wrong; and at 10 000 km, where a
position can only take whole metres, the city falls apart, and the camera itself moves in 1 m
steps. The cells stay at the origin's precision because a local part never exceeds 1 km.

**To measure** (the owner's machine: `tools/origins.sh captures/origins`): the south view and
the ballad's frame 240 at each offset against the origin's, in pixels and ꟻLIP, with the
difference and the error map beside each capture. With the record before #93 (the commit
before "Store the instances in integer cells"), two things in those captures are not precision:
the Morton keys are taken from the rounded centres, so a few instances near a key boundary
(6 cm) change order, which changes the draw order at equal depth (#38's reordering was 399 px);
and the placement's checksum changes with the offset, as it should. Mesh against fallback and
the A/B harness should still be 0 px at each offset. This session ran in the cloud, without a
GPU: the captures are still to take, and the numbers above are the model's, not the card's.

**Built (2026-09-26, the same cloud session; `docs/HANDOVER.md`):** the record the model
predicted. `Instance` (80 bytes, from 96; 96 again since 2026-11-01 with a scale per axis, D-083's
district) holds an `int3 cell`, a `float3 local`, a unit quaternion, a scale (the largest axis's,
and since 2026-11-01 each axis's share of it), the bounding sphere's centre from the same cell and
its radius;
the frame block carries the culling camera's cell and offset, and every matrix is
camera-relative (`FlyCamera::view_rotation`): a shader gets a position as
`float3(cell − camera_cell) × 1024 + (local − camera_local)`, exact near the camera wherever
the scene stands. The TLAS, the probes and the dust work in a **scene frame** anchored at the
scene's origin (`MeshletScene::origin`; `--origin` sets it), rays starting from
`relative + camera_in_scene`; the placement writes each instance's cell from the origin's;
the Morton order and the cells' spheres (#38) take the cells into account; TAA's and DLSS's
reprojection add the camera's step between frames. The city's instance table shrinks from 96
to 80 MB; the placement's checksum is `4e10743a3499dc0e` (it was `ed6454c65dd1e823`: the bytes
changed). One thing was kept as it was on purpose: `sun_light`'s highlight direction mixed
object space with the camera's world position. It kept doing so, with the camera in the scene
frame (`legacy_camera_position`), so the ballad's highlights would not move. #98 fixed it on
2026-09-30: the half vector now takes the direction from the surface to the camera. The
highlights moved (ballad ꟻLIP mean 0.013–0.018, city 0.013, the mean brightness unchanged;
`reports/2026-09-30-98/`), and the far offsets differ a little less than below. The world
position itself, as first written, moved every
highlight with `--origin`: on the 5070 Ti the first `tools/origins.sh` differed by 63 000
pixels in the city and 42 000 in the ballad at every offset, the same from 10 km to 10 000 km.

**Measured on the 5070 Ti (2026-09-26; `reports/2026-09-27-93/`), D-004's amendment
accepted.** `tools/origins.sh`, each offset against the origin's image:

| Offset | City, record before | City, cells | Ballad, record before | Ballad, cells |
|---|---|---|---|---|
| 1 024 m, 10 240 m (whole cells) | | **0 px** | | **0 px** |
| 10⁴ m | 139 809 px, ꟻLIP mean 0.031 | 2 755 px, 0.0017 | 46 828 px, 0.023 | 1 666 px, 0.0005 |
| 10⁵ m | 344 622 px, 0.041 | 2 579 px, 0.0016 | 111 939 px, 0.033 | 1 666 px, 0.0005 |
| 10⁶ m | 1.12 M px, 0.53 (blocks black) | 2 640 px, 0.0016 | 1.30 M px, 0.35 | 1 665 px, 0.0005 |
| 10⁷ m | 1.34 M px, 0.40 | 2 548 px, 0.0015 | 1.18 M px, 0.28 | 1 666 px, 0.0005 |

Nothing depends on the world position any more (whole cells: 0 px). What remains at the far
offsets does not grow with the distance: it is the rounding of the offset inside a cell (0.06 mm
there, finer at the origin), which the traced sun shadows turn into pixels along the occluders'
edges (910 px with `--no-shadows` for a 1 m move, 5 564 with them) and TAA spreads over its
60 jittered frames, mostly by 4 levels or less (the city's largest ꟻLIP value 0.096, the
ballad's 0.29 on one pixel). Exact 0 px at every whole-metre offset would need the offsets on
a fixed grid (2⁻¹³ m, 0.12 mm); not built. Against the record before, the batch's 26 images all
move a little (the vertex transform rounds differently): every ꟻLIP mean at most 0.0047, the
peaks single silhouette or shadow-edge pixels (D-017 as accepted); the A/B harness, mesh
against fallback and `--show-culled` at 0 px, `tools/validate.sh` clean. The timings, against
the record before (three alternating runs each, `docs/PROFILE.md`): the south view 1.98 →
1.99 ms, the orbit 2.42 → 2.36, the flight 1.96 → 1.94, every page resident 1.96 → 1.94;
cluster cull 1 0.35 → 0.33 ms at the south view and 0.54 → 0.48 in the orbit. As first written
the cull rebuilt the quaternion's matrix at each of a cluster's points (its centre, the LOD's
two centres, the cone's apex and axis), and the streamed views lost 0.06–0.19 ms under async
compute; it now builds the instance's pose once per cluster (`InstancePose`).

## Loading screen (issue #25, 2026-09-25)

The city starts through `forge_app::run_loading`, like the ballad
([asteroids.md](asteroids.md), "Loading screen"):
- **On the thread:** the props cook, or load from the cache, while the window shows the
  loading animation. From a warm cache that takes milliseconds; after a cook-version change
  (like #51's) it is several seconds of cooking, and the window no longer sits frozen.
- **Shaders compile ahead:** after a shader change, the city's entries in
  `cache/shaders/city-blocks.entries` compile behind the loading screen too.
- **Unchanged:** every capture, the frame numbering and the profile.

## The sky and the probes beside the geometry: async compute (issue #77, 2026-09-25)

Besides its graphics queue, the GPU has queues of its own for compute and for copies, which
run at the same time. A pass can now ask for one of them, and the render graph synchronizes
the queues itself (D-020):
- **On the compute queue:** the sky's tables (`sky/sky-view table`, `sky/aerial
  perspective`, `sky/irradiance`) and the probes' update (`gi/probe rays`, `gi/probe state`,
  `gi/probe blend`). They run while the graphics queue culls and draws the geometry.
- **On the transfer queue:** the streamed cluster pages' copies (`streaming/upload`).
- **The frame.** Each queue gets batches of passes, placed as early as their inputs allow.
  A batch waits for another queue only where a resource crosses between them, and only if its
  queue has not waited for it already. The frames after a streaming copy no longer wait for
  it, which saves one graphics batch (#104). The frame ends on the graphics queue, after
  every other batch.

| View (1600 × 900) | before | async |
|---|---|---|
| south view | 2.36 ms | 2.25 ms |
| orbit | 2.86 ms | 2.79 ms |
| flight | 2.23 ms | 2.15 ms |
| every page resident | 2.24 ms | 2.19 ms |

The profiler names the zones of the other queues (`gi/probe rays [compute]`). They read
longer than before (the probes 0.60 → 1.35 ms), since they share the GPU with the geometry:
the frame's GPU time is now its span over the queues (docs/PROFILE.md). `FORGE_ASYNC=0` puts
every pass back on the graphics queue, as before; the times then match the build before.

Checks:
- Every capture of the city, the ballad and the bench is at 0 px against the build before,
  and with `FORGE_ASYNC=0` against the async build (#71's known flake aside).
- Synchronization validation is silent on every demo and path, async on and off.

**Next:** the probes still wait for the previous frame's resolve, which reads their atlases.
Double-buffering the atlases and the sky's tables lets them start during the previous frame's
tail, but on the 5070 Ti that gains nothing. They then contend with the resolve (south
2.06 → 2.13 ms, #95; `docs/PROFILE.md`), so the change is kept as a patch in
`reports/2026-09-30-95/` for AMD. On the RTX 3080 (2026-10-11) it gains 0.23 ms of frame time
in the 900p south view but nothing at 1440p (−0.04 south, +0.05 in the flight), so it stays out
there too.

## The sky's reflection in the streets (issue #68, 2026-09-25)

The probes (#53, below) darkened the sky's light in the streets, but not its reflection. So
asphalt in shadow still mirrored the open sky at grazing angles: a blue sheen, with sparkles
where its normal map tilts the reflection towards the bright horizon.

Now the reflection dims as the probes' light does:
- **The mirror direction.** Each pixel's probe lookup also reads the probes' irradiance for a
  normal along the mirror direction, from the same eight probes with the same weights: one
  more fetch per probe.
- **The share.** That light over the open sky's in the same direction, per channel and at
  most 1, scales the sky in the reflection. It is 1 in the open and small along a street,
  where the buildings hide the horizon. Lazarov rescaled Black Ops II's reflection probes by
  the local irradiance at the normal, and Unity HDRP's probe volumes read it along the mirror
  direction and only darken (CREDITS.md).
- **The glass** keeps its mirror rays (#50): they see the buildings for themselves.

![The two street views, before and after: the asphalt in shadow loses the open sky's blue sheen and most of its sparkles, while the asphalt in the sun keeps its look](images/city-blocks-probe-reflection.png)

**The normal instead of the mirror direction.** The same share taken at the surface's normal
would cost nothing, since the lookup computes both of its terms already. But at grazing
angles the normal looks up at the strip of sky between the roofs, not along the street, and
most of the sparkles stayed.

**Cost** (RTX 5070 Ti), GPU ms a frame, the mean of two alternating runs each:

| | before | after | `shading/standard` |
|---|---|---|---|
| south view, 1600 × 900 | 2.59 | 2.62 | 0.28 → 0.34 |
| south view, 2560 × 1440 | 4.13 | 4.24 | 0.72 → 0.87 |
| street view, 2560 × 1440 | 3.43 | 3.49 | 0.36 → 0.44 |
| flight at 300 m/s, 2560 × 1440 | 3.66 | 3.81 | 0.67 → 0.80 |

The buildings' pass takes the cost, and the ground's (`shading/layered`) hardly changes.
A pass of its own for the lookup would save only 0.09 ms at 1440p, and at the interpolated
normal half of the sparkles came back (#70, parked).

**Stability:** pixels changing by more than two levels, with a static camera and TAA on:

| | frame 300 → 301 | frame 300 → 332 (same jitter) |
|---|---|---|
| south view, before | 2.04 % | 0.18 % |
| south view, after | 2.05 % | 0.18 % |
| street view, before | 1.48 % | 0.026 % |
| street view, after | 1.31 % | 0.024 % |

The street view now changes less from frame to frame: the sparkles were most of what moved
on its asphalt.

**Checks:**
- With `--no-probes` every capture of the city, mesh and fallback, streamed and in the
  gallery, is identical to the previous build, as are the ballad and the bench.
- Mesh against fallback stays at 0 with the probes on: the city, its orbit and the gallery.
- Synchronization validation is silent on every demo and path.

## Light from the street: probes (issue #53, 2026-09-25)

Until now a shaded wall got the open sky's light everywhere (#47), and GTAO took off only its
first metres (#48). So a street between 40 m buildings was lit like a rooftop. It also missed
where most of a wall's sky light comes from: the sunlit ground bouncing back, which in a
street is often in shadow.

The probes (DDGI, D-036) measure what each place really receives: the sky the buildings leave
and the light bouncing off them. Rays update them every frame, so they follow the sun
through `--day`.

![Above: the street view without and with the probes. Below: the south view without and with them. The shaded brick front, the street in shadow and the towers' shaded sides lose the open sky's blue and take the light of what faces them](images/city-blocks-probes.png)

![The same views showing only the sky's and the city's light on white surfaces (U): the open sky's without the probes, the probes' with them. The streets darken between the buildings, the feet of the walls take the ground's light, and the shaded sides take their neighbours' colours](images/city-blocks-probe-light.png)

**How:**
- **The cascades.** Five of 24 × 12 × 24 probes, 4, 8, 16, 32 and 64 m apart, follow the
  camera. The finest reaches 40 m around it, the coarsest 640 m, and the open sky's light
  takes over beyond.
- **The rays.** Each probe traces 128 rays a frame. A hit is lit by the sun (a shadow ray)
  and by the probes themselves, so the light bounces once more every frame; a miss takes the
  sky-view table.
- **The maps.** Each probe keeps the irradiance (6 × 6 texels) and the distance to what its
  rays met (14 × 14), and each update keeps 97 % of what they held.
- **Settling.** In its first 8 updates a probe moves out of walls and away from nearby
  surfaces, and it turns off inside buildings or where nothing is near; then it keeps its
  place. About a fifth of each cascade lights something.
- **Shading.** Each pixel blends the eight probes around it, weighted by whether each can see
  it, in place of the open sky's light. GTAO still darkens the contacts, and what the glass's
  mirror rays meet takes the probes' light too.

```
city-blocks --view=-8,1.7,1135,-50,10
```

`r.probes` turns the probes off and on (`--no-probes`), and `r.show.gi` shows their light alone
(`--show-gi`). `--probe-rays N` and `--probe-cascades N` change the defaults, and
`--view x,y,z,yaw,pitch` starts the camera anywhere, e.g. in a street.

**Cost** (RTX 5070 Ti), GPU ms a frame:

| | without | with | the probes' passes | their sampling |
|---|---|---|---|---|
| south view, 1600 × 900 | 1.83 | 2.60 | 0.58 | 0.19 |
| south view, 2560 × 1440 | 3.06 | 4.10 | 0.62 | 0.46 |
| flight at 300 m/s, 2560 × 1440 | 2.91 | 3.68 (worst frames 3.94) | 0.41 | 0.37 |

- **The passes.** `gi/probe rays` is 0.37–0.40 ms, `gi/probe blend` 0.20 ms and
  `gi/probe state` under 0.01 ms. In the flight they are cheaper, 0.41 ms, since most of the
  volume there is empty air.
- **The sampling** in the resolve and the mirror rays grows with the pixels.
- **Memory:** 85 MiB: the two atlases (53 MiB), the rays (35 MiB) and the probes' state.

**Stability:** pixels changing by more than two levels, with a static camera and TAA on:

| | frame 300 → 301 | frame 300 → 332 (same jitter) |
|---|---|---|
| south view, without | 1.54 % | 0.089 % |
| south view, with | 2.04 % | 0.18 % |
| street view, without | 1.30 % | 0.029 % |
| street view, with | 1.48 % | 0.026 % |

- **Ray directions.** They repeat with TAA's 8-frame jitter, as the ambient occlusion's noise
  does. A new random rotation every frame kept the maps wandering (0.27 % on the south view).
- **The south view.** Its extra change is in single pixels at window edges, which the darker
  shade makes more contrasted.
- **In motion.** Along the flight, 0.13 % of the pixels change from one frame to the next
  differently from the same flight without probes (by more than 16 levels; `imgdiff --then`).
  The LOD pops of #65 measured 2.4 %.

**Found on the way:**
- **A remainder that came out unsigned.** On this driver, `-281 % 24` came out as 23 where
  the SPIR-V's signed remainder means −17. That put the probes behind the camera 16 cells
  from where they were sampled: brown ground, lit by rocks 64 m away. `wrap_cells` now only
  takes remainders of positive numbers.
- **Probes that never settled.** Some probes between two surfaces kept moving and switching
  on and off (35 a frame on the street view), and each switch restarted their maps: the
  street view's slow change was 0.61 %. Probes now settle after 8 updates.

**Checks:**
- With `--no-probes` every capture of the city, mesh and fallback, streamed and in the
  gallery, is identical to the previous build, as are the ballad and the bench.
- The culling harness and mesh against fallback stay at 0.
- Synchronization validation is silent on every demo and path, the probes included.
- New tests cover the octahedral map and its border, the cascades' reach and the rays'
  rotation.

**Left for later** (issues filed):
- **Reflections.** The probes darken the sky's light but not its reflection, so shaded
  asphalt still mirrors the open sky (#68, done: see above).
- **Moving geometry.** A settled probe does not move again, so doors and vehicles will need
  their probes woken (#69).
- **Sampling cost.** The lookup could move out of the resolve into a pass of its own (#70:
  tried after #68, the pass costs almost what it saves).

## A day over the city (issue #57, 2026-09-25)

`--day S` runs a day in S seconds, then a night (below), then again (`--fixed-step --step-hz N` steps
it at N Hz, to script what a fast frame rate does). The sun rises 4° below the eastern horizon,
crosses the south at 70° and sets in the west. Everything that follows the sun runs per frame
already:
- the sky-view table and the aerial perspective (#43);
- the sky's irradiance (#47);
- the shadows (#45, #54) and the reflections (#49, #50).

The sunlight's colour is recomputed per frame through the air: white at noon, orange at the
horizon, nothing below it. The exposure follows the scene through the ballad's histogram
metering and automatic exposure (D-022). Without `--day`, the city keeps its fixed EV 15 and
its pixels.

![A 20 s day at frames 20, 90, 250, 600, 950 and 1170: twilight, the morning's long shadows, noon, the afternoon, and the sunset's orange on the western faces](images/city-blocks-day.png)

```
city-blocks --day 60
```

**Cost:** the luminance histogram, 0.016 ms. **Checks:** without `--day` the city's captures
are identical to the previous build; with it, synchronization validation is silent on both
paths.

**And the night** (D-046, #164, 2026-10-04): `--day S` now runs on through a night as long,
under the Moon and the stars; `--time-of-day` takes 0–2 (1.5 midnight). The night's options:
`--moon-age` (lunations, 0.4), `--moon-fill` (the Moon's light as a soft fill instead of a key
light with traced shadows), `--night-stops` (how far under the eye's adaptation the night is
shown, 2), `--star-gain` (16), `--no-purkinje`, and `--real-sky` (the catalogue's stars and the
real Moon; `r.sky.real` switches it) with `--fov` for a telephoto. `docs/demos/island.md`, "The night", has the
details and the images.

## Coated glass (issue #56, 2026-09-25)

A row now carries its reflectance, Fresnel's F0 at normal incidence (D-007's render layer).
The default is 0.04, which every row used until now: stone, plaster, plastic, uncoated glass.
The city's glass gets its own values:
- **The dark glass towers** are coated curtain walls: F0 0.3, smooth (exponent 300), and flat,
  with no normal map, since a bumpy mirror would alias.
- **The windows** are mildly coated: 0.08.

With #50's mirror rays, the towers now mirror the sky above and the buildings in front of them.

![The glass tower before and after: its upper floors mirror the sky, its lower ones the brick and plaster buildings facing it](images/city-blocks-curtain-wall.png)

**Stability**, on the static south view: 1.54 % of pixels change by more than two levels from
frame to frame, and 0.087 % over 32 frames. That is the same as the view without the coating
(0.09 %): the reflections alias no more than the geometry they mirror.

**Cost:** none. The glass traced its mirror rays already; the south view is 1.975 ms, the 1440p
flight 2.668 ms.

**Checks:**
- With every row at 0.04, the south view moves in 141 pixels by up to 4 levels. That is the
  compiler's arithmetic now that F0 is a row value and no longer a folded constant; two runs
  are identical.
- The ballad and the bench are identical, and mesh against fallback is at 0.
- Synchronization validation is silent.

## Soft shadows (issue #54, 2026-09-25)

The sun is a disc 0.53° across, so a shadow's edge softens with the distance to its occluder:
about 1 cm of penumbra per metre. Each shadow ray now aims at a point of the disc. A pixel
takes the eight points of a Vogel disc (the golden-angle spiral) over TAA's 8-frame jitter
cycle, turned by an angle of its own from #48's noise (`noise.slang`), and TAA averages them
into the penumbra: one ray per pixel, as before, and no denoiser. The first version used
independent noise points per frame, which left streaks in wide penumbrae (#55).

The effect shows most at a low sun: a lamp post's thin shadow fades along its length, as its
post covers less and less of the disc, and a building's long shadow blurs towards its far end.

![A sun of 20°: hard shadows, then soft ones: the lamp posts' shadows fade, the buildings' far edges soften](images/city-blocks-soft-shadows.png)

**Stability**, on the static south view at a 20° sun (pixels changing by more than two
levels):

| | frame 300 → 301 | frame 300 → 332 (same jitter) |
|---|---|---|
| hard | 1.48 % | 0.035 % |
| soft, independent points (#54) | 1.54 % | 0.035 % |
| soft, the Vogel disc (#55, shipped) | 1.54 % | 0.036 % |

**Cost:** nothing measurable at 1600×900 (1.981 → 1.977 ms, noise). At 1440p, 0.02 ms: the
flight 2.646 → 2.670 ms, `shading/standard` 0.512 → 0.525 ms. The rays are a little less
coherent.

**Checks:**
- With `--hard-shadows`, the city's three captures are identical to the previous build.
- The ballad (radius 0) and the bench are identical, and mesh against fallback is at 0.
- Synchronization validation is silent.

## The city in the glass (issue #50, 2026-09-25)

The smooth rows now trace their mirror ray against the shadows' TLAS (D-031's step): the
windows and the dark glass, Blinn-Phong exponent 60 and above. Glass is flat, so one ray per
pixel is the whole reflection: no noise and no denoiser (but aliasing under TAA's jitter, which
#176 settles below). A miss keeps the sky of #49.
- **The hit data:** the BLAS cuts stay on the GPU after the build (34 MiB), with each
  triangle's section. A hit reads its instance (the TLAS record's custom index), the cut
  triangle and its row.
- **The hit's light:** the row's colours mixed by the instance, times its texture's average
  (the last mip). The sun comes through its own shadow ray, the sky's light through its SH
  coefficients.
- **The start:** a hit counts from 1.5 m on. The traced cut may stand up to a metre in front
  of the drawn surface, and a window would otherwise reflect its own facade.

`--no-ray-reflections` / `r.reflections.rays` keeps the sky alone. Devices without ray queries have only the
sky.

![The dark towers without the mirror rays and with them: the lower half reflects the neighbouring tower and the buildings below instead of the sky](images/city-blocks-ray-reflections.png)

The effect is modest. Uncoated glass reflects 4 % head-on, and the rays mostly replace the
sky with darker buildings, lower on the towers and at grazing angles. Coated curtain walls
(20–40 %) need a reflectance per row, a material decision left for later.

**Cost:**

| RTX 5070 Ti | #49 | the rays compiled in, off (`--no-ray-reflections`) | on |
|---|---|---|---|
| `shading/standard`, 1600×900 | 0.155 ms | 0.187 ms | 0.274 ms |
| the south view | 1.824 ms | 1.864 ms | 1.953 ms |
| `shading/standard`, the 1440p flight | 0.366 ms | 0.436 ms | 0.525 ms |
| the flight | 2.497 ms | 2.571 ms | 2.664 ms |

The ray code costs registers in the whole resolve (0.03–0.07 ms, even switched off), and the
rays 0.09 ms. Tracing in a pass of its own over the tiles that hold smooth rows would leave
the resolve as it was.

*Since #52 (2026-09-25)* the rays run in `shading/reflections`, over the tiles the standard
pass lists as holding smooth rows. The resolve shades them with the sky and stores the mirror
direction and the weight W of what a ray meets there instead. The pass traces and adds
W × (hit − sky), the same sum. The resolve is back to its cost without rays:

| RTX 5070 Ti | rays in the resolve (#56) | rays in their own pass |
|---|---|---|
| the south view | 1.975 ms (`shading/standard` 0.278) | 1.919 ms (0.163 + reflections 0.079) |
| the 1440p flight | 2.668 ms (0.523) | 2.611 ms (0.376 + reflections 0.098) |

The images agree to within the split's arithmetic. 0.55 % of the south view's pixels move by
more than two levels (at most 21, on glass), and bloom spreads ±1 over 5 %.

**Checks:**
- With `--no-ray-reflections`, the city's three captures are identical to the previous build,
  and without ray queries (`FORGE_NO_RAY_QUERY=1`) the switch changes nothing.
- The ballad and the bench are identical, and mesh against fallback is at 0.
- Synchronization validation is silent.

*Since #176 (2026-10-07, D-050)* the rays' light has a history of its own. One exact ray a pixel
lands somewhere else on the towers across the street with every jitter, and TAA, which follows
the glass and not what it reflects, could not settle it: the towers' glass shimmered.
- **What the pass keeps:** per pixel, what the ray adds before the exposure, and the view depth
  of the *virtual point* it showed. That point is the hit seen behind the mirror, on the pixel's
  view ray, as far as the surface plus the ray's length.
- **How it reprojects:** the virtual point is moved with the camera, as TAA moves a surface. The
  previous frame's four texels around it count while their own virtual points would land within
  about a pixel of it (a disocclusion in the reflection drops them). Each frame's ray is blended
  in at a tenth.
- **What keeps the frame's ray alone:** a mover in the reflection, glass on a mover, a cut, a new
  window size, and the reflections switched off. Glass pixels that ask no ray this frame (a pane's
  edge under the jitter) carry their history over.
- `--no-reflection-history` leaves each ray to TAA, as before.

**The glass's shimmer** (the default view, frames 200–214 held still; pixels moving by 8 codes or
more, left and right towers):

| | TAA | DLAA (`--dlaa`) |
|---|---|---|
| each ray alone | 9.1 % / 11.2 % | 0 % / 0 % (at most 5 codes) |
| with the history | 3.2 % / 6.2 % | 0 % / 0 % |
| no mirror rays | 2.4 % / 4.5 % | 0 % / 0 % |

Dollying in at 3 m/s, the glass's pixels per frame step that change unlike a 2 × 2 supersampled
run: with TAA 3.2 % / 2.7 % → 1.9 % / 1.4 %; with DLAA 0.95 % / 0.31 % → 0.45 % / 0.13 % (0.64 %
/ 0.20 % without the mirror rays). Blending in a twentieth or a thirtieth instead of a tenth
changes nothing measurable. Interactive runs use DLAA where the device has it and scripted ones
TAA, so these measurements are taken both ways. The owner, trying it live on 2026-10-07: "I
don't see it shimmering".

**Cost:** 0.023 ms beside the rays and 0.003 ms of clear ([PROFILE.md](../PROFILE.md)).

## The sky's reflection (issue #49, 2026-09-25)

Every surface now reflects the sky as a dielectric does (D-031). Schlick's Fresnel gives 4 %
facing the camera, rising towards grazing angles, and a rough surface's rise is bounded by its
roughness. What is reflected:
- on smooth surfaces, the sky-view table in the mirror direction: the sky above the
  horizon, the planet's hazy ground below it;
- on rougher ones, a blend towards the sky's irradiance (#47), since the table has no
  blurred levels;
- scaled by a specular occlusion from GTAO (Lagarde and de Rousiers 2014).

The diffuse part keeps what the Fresnel term leaves. The table's frame and index ride in the
sky-light buffer after the nine coefficients.

The effect is where it should be. The windows take the sky's colour. The dark glass towers turn
towards the sky along their grazing edges. The street far ahead gets a faint sheen.
`--no-reflections` / `r.reflections.sky` draws without.

![The dark glass tower and the skyline without the sky's reflection and with it](images/city-blocks-reflections.png)

**Cost:** about 0.01 ms of shading at 1600×900 (the frame 1.820 → 1.824 ms) and 0.03 ms at
1440p (the flight 2.468 → 2.497 ms).

**A bug on the way.** `sun_light` computed its highlight's direction to the camera in a local
named `view`, from the object-space position. The new world-space `view` parameter was
shadowed by it, and Slang accepted the redeclaration. The first captures reflected the sky at
normal incidence as if it were grazing: white windows. Debug views narrowed it down, and the
local is now `highlight_view`. The highlight itself is unchanged, since the captures without
reflections are identical.

**Checks:**
- With `--no-reflections`, the city's three captures are identical to the previous build.
- The ballad and the bench are identical, and mesh against fallback is at 0.
- Synchronization validation is silent.

## Ambient occlusion (issue #48, 2026-09-25)

The sky's light is now occluded where the depth around a pixel hides part of the sky. The
method is GTAO (Jimenez et al. 2016, D-030), ported from Intel's XeGTAO (MIT; the notice is in
`shaders/third-party/`). It runs four passes a frame, all from the depth (`forge_render::gtao`):
- **`ao/depth chain`**: every pixel's distance along the view axis, and four levels below
  it, each a 2×2 average weighted towards the near samples;
- **`ao/gtao`**: per pixel, 3 directions and 3 samples each way along each, read from the
  level that matches the sample's distance. The highest horizons bound the visible arc,
  integrated against a normal rebuilt from the depth. The effect radius is 1.5 m
  (`--ao-radius`), widened by XeGTAO's factor of 1.457;
- **`ao/denoise`**: a 3×3 blur that does not cross depth edges.

The resolve scales the sky's irradiance (#47) by it, with the paper's multi-bounce fit: a
white wall loses less than a dark one. The sun keeps its own shadow ray. The effect lives
in contacts and recesses: the inside of a basin, the foot of a pedestal, window reveals, the
base of a building. In the sun it touches only the sky's part of the light, so it shows
most on the shaded sides.

![Left to right: without AO, with it, and the occlusion alone (V); the gallery's fountain and terrace, cropped](images/city-blocks-ao.png)

**Stability.** The noise that places the samples changes every frame, and TAA averages it.
XeGTAO's noise repeats every 64 frames, which is 8 cycles of TAA's jitter, so TAA's history
drifted between patterns. Repeating the noise with the jitter (every 8 frames) fixes that.
On the static south view, pixels changing by more than two levels:

| | frame 300 → 301 | frame 300 → 332 (same jitter) |
|---|---|---|
| without AO | 1.55 % | 0.09 % |
| AO, XeGTAO's 64-frame noise | 1.61 % | 0.24 % |
| AO, the noise on the jitter's 8 frames | 1.60 % | 0.10 % |

A second denoise pass changed neither figure (1.59 % and 0.10 %) and cost 0.04 ms at 1440p,
so there is one.

**Cost** (RTX 5070 Ti):

| | without | with | the passes |
|---|---|---|---|
| the south view, 1600×900 | 1.683 ms | 1.852 ms | chain 0.026, gtao 0.084, denoise 0.019 |
| the flight at 1440p | 2.204 ms | 2.456 ms | chain 0.046, gtao 0.156, denoise 0.048 |

**Checks:**
- With `--no-ao`, the city's three captures are identical to the previous build.
- The ballad and the bench are identical (0 pixels), and mesh against fallback is at 0 with
  AO on (the occlusion reads only the depth, the same on both paths).
- Synchronization validation is silent, with the occlusion view too.

## Sky light (issue #47, 2026-09-25)

The shaded sides were lit by the ballad's model for space: a constant wrap and a bluish fill,
1–3 % of the sun, the same in every direction. Now they take the light the sky and the ground
send them.
- **`sky/irradiance`** projects the sky-view table (sky and sunlit ground, per unit of the
  sun's illuminance) onto nine spherical-harmonic coefficients, convolved with the clamped
  cosine (Ramamoorthi and Hanrahan 2001). One workgroup sums 4096 directions and reduces them
  in a fixed order, so the result is the same on every run.
- **The resolve** adds that irradiance for the pixel's normal to the sun's light, on every
  class of material. The ballad and the bench, which have no sky, keep the constant fill.

What a surface receives, per unit of the sun's illuminance above the air (logged at frame 30):

| sun | roof | wall facing the sun | wall facing away | floor (the ground's bounce) | the sun on a roof |
|---|---|---|---|---|---|
| 63° (default) | 0.075 | 0.204 | 0.195 | 0.286 | 0.772 |
| 20° | 0.051 | 0.105 | 0.090 | 0.096 | 0.235 |

The sky alone gives a roof 0.075 of the sun, about 10 klux, as a clear sky does. Most of a
wall's light comes up from the planet's sunlit ground (albedo 0.3). Nothing occludes it yet:
a wall at the foot of a tower gets the same light as one in the open, except for what the
ambient occlusion of #48 (above) takes away.

![Sun at 63° (top, EV 15) and 20° (bottom, EV 13): the constant fill on the left, the sky light on the right](images/city-blocks-sky-light.png)

**Cost:** `sky/irradiance` takes 0.016 ms, its single group's latency, and shading does not
change. The south view goes 1.660 → 1.677 ms, the 1440p flight 2.192 → 2.200 ms.

**Checks:**
- With `--no-sky-light`, the city's three captures are identical to the previous build.
- The ballad and the bench are identical (0 pixels), and mesh against fallback is at 0 in
  the city too.
- Synchronization validation is silent.

## Shadows (issue #45, 2026-09-25)

The sun casts ray-traced shadows (D-008's first tier, D-029): the buildings over the streets,
the lamp posts on the sidewalks, the rocks on each other.
- **The structures, built once at start-up:** one bottom-level structure per prop, from a cut
  of its cluster DAG that fits 40 000 triangles (600 000 for the terrain; since 2026-10-30 a
  prop of up to 250 000 is traced whole, D-029 amended, and the city's are all larger); one
  top-level structure over the million placed instances, its records written from the instance
  table on the GPU. The BLASes take 58 ms, the TLAS 12 ms, 278 MiB in all.
- **The rays:** the resolve traces one shadow ray per sun-facing pixel (a ray query, the first
  hit ends it).
- **Options:** `--no-shadows` or `r.shadows` draws without. Devices without ray queries have none.

![The south edge at a sun of 20°, without shadows and with them](images/city-blocks-shadows.png)

| RTX 5070 Ti | without shadows | with shadows |
|---|---|---|
| the south edge, 1600×900 | 1.591 ms | 1.660 ms (standard 0.094 → 0.136, layered 0.030 → 0.040) |
| the flight at 1440p | 2.023 ms | 2.192 ms (standard 0.203 → 0.326, layered 0.041 → 0.057) |

## The sky (issue #43, 2026-09-25)

The city stands on the surface of an Earth-sized planet under the ballad's atmosphere
(Hillaire 2020, D-023). The flat background is gone; three passes a frame replace it:
- **`sky/sky-view table`**, 192 × 108 directions around the camera;
- **`sky/aerial perspective`**, a 32 × 32 × 32 volume to 8 km;
- **`sky/compose`**, the sky and the sun's disc behind the city and the haze of distance
  over it.

The sunlight on the city is the sun seen through the air: warm and dimmer at a low sun.
`--sun-elevation` sets it.

![The city from the orbit at a sun of 63° (the default, EV 15), 20° (EV 14.5) and 6° (EV 13)](images/city-blocks-skies.png)

```
city-blocks --stream-pool 0 --orbit --frames 241 --capture sky.png --capture-frame 240 --sun-elevation 20 --ev100 14.5
```

**Cost:**
- at 1600×900 the three passes cost 0.014 + 0.011 + 0.024 ms (the south view 1.491 → 1.541 ms);
- at 1440p the compose takes 0.055 ms (the flight 1.868 → 1.938 ms).

The sun's disc is clamped below fp16's range once pre-exposed. Bloom (issue #44, 4 %, `r.bloom`) spreads it
into its surroundings: 0.043 ms at 1600×900, 0.078 ms at 1440p (the flight 1.938 → 2.023 ms).

## Materials (issue #20, 2026-09-25)

Every prop is made of a row of the material table (D-007, D-026) instead of the ballad's rock
and ice. Each mesh names its row, and every instance of it mixes the row's two colours by its
own hash:

| Prop | Material |
|---|---|
| terrain | grass |
| house-narrow, terrace | red brick |
| corner-block, school | brown brick |
| house-wide | ochre plaster |
| apartments, clinic | cream plaster |
| hotel | sandstone |
| office, warehouse, tower-wide | concrete |
| tower-slim | dark glass (a sharper highlight) |
| boulders, rubble | rock |
| column | marble |
| fountain | stone |
| lamp post | painted metal |

**Textures.** The textures are procedural: rock, concrete, brick and grass, albedo and normal
maps, 512 × 512 with their mips. They are generated in parallel at start-up in 140 ms and
take 10.7 MiB. The island adds gravel, scree and scrub for its valleys (#118, 210 ms). Cluster pages hold no texture coordinates, so the textures are projected along
each object's axes (triplanar) and sampled with the derivatives the visibility resolve
reconstructs. A value noise over several repeats varies their brightness, so the grass does
not show its 12 m tile. The texture level of detail is checked against a fragment shader's
in `docs/demos/meshlets.md` ("Textures and the mip check").

![Close-ups from the gallery: red brick, ochre plaster, a dark-glass tower next to concrete, rock; every window is glass (#41)](images/city-blocks-materials.png)

**What it costs** (RTX 5070 Ti):

| View | Shading before (one untextured pass) | `shading/standard` | GPU per frame |
|---|---|---|---|
| the south edge, 1600×900 | 0.052 ms | 0.099 ms | 1.257 → 1.249 ms |
| the flight at 1440p, TAA | 0.090 ms | 0.215 ms | 1.652 → 1.788 ms |
| the same with glass windows (#41) | | 0.215 ms | 1.830 ms |
| the south edge with glass windows (#41) | | 0.100 ms | 1.465 ms (the culls 0.36 + 0.38) |
| the south edge with streets (#42) | | 0.091 + layered 0.030 ms | 1.491 ms |
| the flight at 1440p with streets (#42) | | 0.206 + layered 0.05 ms | 1.868 ms |

The flight's frame stays under 1.8 ms against the 8.33 ms of the 120 fps target.

**Windows (issue #41, D-027).** A building has two material sections: its facade, and its
window panes, the flat backs of the recesses. Each facade row in the table is followed by
the row its windows take: dark, bluish, a sharp highlight. The sections go through the cook:
- vertices on their borders are split;
- the simplifier may cross a border, but pays half a metre of error to do so, so windows
  keep their glass until they are a few pixels wide;
- a cluster holds up to two sections, its triangles sorted by section.

The buildings cook to 3–4 % more clusters. The south view draws 58 k clusters and 3.72 M
triangles instead of 50 k and 3.43 M.

*Fixed in #51 (2026-09-25):* at coarse levels some panes showed a triangle in the facade's
colour. Simplification had moved a corner onto the facade's copy, and a triangle took its first
vertex's section. It now takes the section most of its vertices carry (cook version 4):

![One window column of the south view, left to right: before the fix, after it, and at full detail (`--no-lod`)](images/city-blocks-window-sections.png)

A sliver remains where two of a pane's corners moved.

**Streets (issue #42, D-028).** The terrain's row is a layered one: a layer map, a byte per
square metre, generated from the city's grid (45 ms), picks per texel among the rows after
it:
- asphalt down the streets, sidewalks 3.5 m wide along them;
- paving around the plaza crossings, grass on the lots;
- rock where the hills rise steeply.

The layered pass blends the two heaviest layers around each pixel. It costs 0.031 ms on the
south view.

## The flight (issue #13, 2026-09-25)

The closing measurement of Phase 1: the city flown at 300 m/s with streaming on, at 1440p,
through TAA.

```
cargo run --release -p city-blocks -- --width 2560 --height 1440 --fly
```

| 2560 × 1440, RTX 5070 Ti, LOD 1 px, TAA, streamed through 512 MiB | GPU per frame | frame p50 / p99 / worst |
|---|---|---|
| **the flight at 300 m/s** (a 29 s lap, 20 000 frames) | **1.64 ms** | 1.65 / 2.04 / **2.58 ms** |
| the south edge | 1.58 ms | 1.56 / 1.96 / 2.37 ms |
| the orbit (the whole city from 1.5 km) | 2.19 ms | 2.18 / 2.65 / 6.66 ms |
| the flight through the indirect-count fallback (`--force-fallback`) | 2.33 ms | 2.37 / 2.88 / 6.04 ms |

- **The target was 120 fps (8.33 ms).** The flight's worst frame is 2.58 ms and its median
  frame is five times inside the budget. The frames are unthrottled (MAILBOX) and the
  GPU sets them: the CPU works 0.25 ms of each.
- **The flight streams little.** 540–720 pages are resident, 0–1.6 are uploaded a frame in
  real time, and nothing waits (the counters under "Streaming" above).
- **TAA** costs 0.15 ms at 1440p (motion vectors 0.02, resolve 0.13). It is on by default:
  at 300 m/s the window grids and rock fields shimmer without it (`r.aa`, `--no-taa`).
- **Where the time goes** in the flight (F1 overlay below):
  - the culls 0.72 ms (instance 0.32, clusters 0.19 + 0.20);
  - hardware and software raster 0.57;
  - resolve 0.09 and TAA 0.15.
- **The RTX 3080** half of the target (60 fps at 1440p) holds with twice the margin
  (#39, "On the RTX 3080" below).

![The flight at 300 m/s at 1440p with the F1 overlay, re-taken with the materials, glass, streets, sky, bloom and shadows of #20 to #45](images/city-blocks-profile.png)

**Golden captures** (1600 × 900, every page resident, so that a capture does not depend on
the I/O's timing; re-taken with the materials, glass, streets, sky, bloom and shadows of #20 to #45). Two runs of each are identical to
the pixel.

| The south edge, frame 60 | The orbit, frame 240 |
|---|---|
| ![The city from its south edge](images/city-blocks-south.png) | ![The whole city from 1.5 km](images/city-blocks-orbit.png) |
| **The flight, frame 600** (`--fly --fixed-step`) | **The gallery, frame 60** (`--gallery`) |
| ![The flight 10 s in](images/city-blocks-flight.png) | ![The twenty props](images/city-blocks-gallery.png) |

```
city-blocks --stream-pool 0 --frames 61 --capture south.png --capture-frame 60
city-blocks --stream-pool 0 --orbit --frames 241 --capture orbit.png --capture-frame 240
city-blocks --stream-pool 0 --fly --fixed-step --frames 601 --capture flight.png --capture-frame 600
city-blocks --gallery --frames 61 --capture gallery.png --capture-frame 60
```

**What a starved pool looks like.** The same flight frame with every page resident, then
through a 16 MiB pool: too small for the cut, so the distant buildings stand as their
coarse root boxes. The surfaces lose their detail but stay whole (the third panel shows
the pixels that differ):

![Every page resident, a 16 MiB pool, and the pixels that differ](images/city-blocks-streaming-fallback.png)

### On the RTX 3080 (issue #39, 2026-10-11)

The other half of #13's target, 60 fps at 1440p on a 3080-class card, measured on the server
PC: RTX 3080 10 GB, driver 617.42, i7-9700K (8 threads), Vulkan SDK 1.4.357, at 471efdd. The
sun's shadows go through SIGMA (NRD 4.18.0), TAA is on, and the window holds 2560 × 1440 for
the whole run (the swapchain's extent in the log), on a 1080p screen.

```
city-blocks --width 2560 --height 1440 --fly --frames 20000 [--force-fallback]
asteroids --fixed-step --width 2560 --height 1440 --frames 600
```

| 2560 × 1440, RTX 3080, LOD 1 px, TAA, SIGMA | GPU per frame | frame p50 / p99 / worst |
|---|---|---|
| **the flight at 300 m/s** (two runs of 20 000 frames) | **7.42 / 7.55 ms** | 7.61–7.72 / 8.97–9.17 / 22–29 ms |
| the flight through the indirect-count fallback (`--force-fallback`) | 8.32 ms | 8.52 / 9.90 / 26.5 ms |
| the ballad, every system on (`--fixed-step`, 600 frames) | 5.21 ms | |

- **60 fps holds.** The budget is 16.67 ms: the flight's median frame is less than half of
  it and its p99 frame 9.2 ms. None of the 149–167 one-second spans of a run has its p99 over
  the budget, so the worst frames (22–29 ms) come one at a time.
- **Where the time goes** in the first flight (zones by group; the async compute zones overlap
  the graphics work):
  - geometry 2.10 ms (meshlet pass 1 0.63, software raster 1 0.66, cluster cull 1 0.41);
  - shading 1.88 (standard 1.07, reflections 0.45, layered 0.35);
  - the sun's shadows 1.25 (the trace 0.45, SIGMA 0.79);
  - TAA with its sharpening and motion vectors 0.95, the sky 0.51, AO 0.41, bloom 0.15;
  - on the async compute queue, the probes 1.19 and the sky's tables 0.49.
- **The fallback** costs 0.8–0.9 ms more than the mesh path: its meshlet pass 1 takes 1.71 ms
  (0.63–0.66 through the mesh shaders).
- **The 5070 Ti's rows** above are from 2026-09-25, before the clouds, SIGMA and the later
  shading. They are not the same frame, so the ratio between the cards is not a measure of
  either.
- **Without NRD** (FidelityFX's denoiser, the default where NRD is missing) the flight took
  7.74 ms (p99 9.49), its `shading/standard` 1.68 ms against 1.07 with SIGMA (not looked
  into). Those runs shared the machine with an installer and had outlying frames (135 ms, and
  170 ms through the fallback). The 135 ms one was not the GPU's: no one-second span of that
  run averaged more than 8.2 ms of GPU. The runs with SIGMA above, on a quiet machine, have
  none.

## The city (issue #35, 2026-09-24)

**The ground** is one mesh through the same DAG and cache as the props:
- 4 km across, a sample every 2 m: **8 M triangles**, 186 k clusters, 14 levels;
- flat in a 2.4 km city square, rising over 300 m into fractal hills of up to 90 m;
- a single mesh has no tile borders, so it cannot crack;
- the mesh's outer edge is locked like a group border, which leaves 173 roots along it;
- cooking takes 12 s once, loading 0.85 s with the props.

**A compute pass places the instances** (`forge_render::placement`, `place_main`), once
before the first frame. A thread per slot writes its instance from the seed and the slot's
index alone. The slots come in category ranges:
- **buildings:** four per block of a 24 × 24 grid of 100 m blocks with 20 m streets,
  chosen and turned by `pcg4d`: 2 304;
- **lamp posts:** every 25 m along both sides of every street: 9 600;
- **plazas:** a fountain and four columns on every fourth crossing: 36 plazas, 180 props;
- **rocks and rubble:** everything else, 987 916 of them, uniform over the hills around the
  city, any turn, a slight tilt, 0.5–1.6× scale, sunk a little.

Every prop stands on the ground height interpolated between the terrain's samples: the
terrain mesh's own vertices, which cooking keeps in grid order.

**Determinism and cost.**
- The CPU mirrors only the mesh choice (the same `pcg4d`), for the scene's per-mesh counts.
- After the pass the table (80 MB since #93's record, 96 before) is read back once: its FNV-1a
  checksum goes to the log (`4e10743a3499dc0e` on every run and on both paths since #93's
  record; `ed6454c65dd1e823` with the record before), and its meshes are checked against the
  mirror.
- Two runs capture the same frame to the pixel.
- The pass takes 3–6 ms once its shader is compiled (384 ms on the first run, compilation
  included).

| The city, from the south edge (1600×900, LOD 1 px) | |
|---|---|
| instances | 1 000 001 (644 G triangles, 15.4 G clusters if all drawn at full detail) |
| drawn | 500 k instances in view; the culls test 28 k work items and 791 k roots; 48 k clusters, 3.32 M triangles drawn (13 k clusters in software: auto mode, far rocks) |
| GPU per frame | **1.05 ms** with every page resident (4.90 before #37): instance cull 0.31, cluster culls 0.23 + 0.23, meshlet pass 1 0.16, resolve 0.05, software raster and merge 0.03, depth pyramid 0.02; **1.12 ms** streamed (below) |
| CPU per frame | 0.25 ms of work (record 0.09, submit + present 0.16), the rest waiting for the GPU |
| memory | every page resident: 1.25 GiB allocated, geometry 1 160 MiB (983 of pages, 89 of cluster records, the instance table 96, 80 since #93's record), work buffers 84; streamed through the default 512 MiB pool, geometry 689 MiB |
| start-up | 13.3 s the first time (the terrain's cook), 0.85 s from the cache |

The orbit (`--orbit`) views the whole city from 1.5 km out at 160 m: 1.52 ms.

**Culling at a million instances (issue #37).** Before, the culls were the frame: 4.1 of
its 4.9 ms went to 526 k work items of 32 clusters for the 500 k instances in view. Most
were far rocks down to their last cluster, with 31 idle lanes. Now an instance whose roots
alone are the cut lists those roots instead, and the cluster culls take them 32 to an item.
- **What changed:** 4.90 → 1.06 ms here, 5.50 → 1.52 ms for the orbit, and the same
  pixels.
- **How:** `docs/demos/meshlets.md`, "Far instances without work items".
- **What is left:** 791 k roots are tested for 48 k drawn clusters, the rest hidden by the
  hills and the buildings. Instance occlusion and a hierarchy over instances are #38.
- **Instance occlusion (#38):** 493 k of the 500 k instances in view are hidden by the
  previous frame's pyramid. They now skip pass 1, and a second instance cull tests them
  against this frame's, so 10 k roots are tested instead of 791 k. The frame goes 2.90 →
  2.65 ms at 1600 × 900 with the probes (`docs/demos/meshlets.md`, "Instance occlusion").
- **Cells of instances (#38):** the table is sorted along a Morton curve after placement,
  and a cell cull tests 64 instances at a time before the instance culls. From the south
  edge, 2.1 k of the 15.6 k cells are listed and 5.8 k are hidden whole. The terrain's work
  items are now written by a whole workgroup instead of one thread. Together, the instance
  culls go 0.40 → 0.14 ms and the frame 2.52 → 2.26 ms. The orbit goes 2.89 → 2.71 ms, the
  flight 2.36 → 2.13 ms, with the same pixels, cells on or off (`docs/demos/meshlets.md`,
  "Cells of instances"). The overlay's instance line counts the cells.

The flight at 300 m/s, 1440p and the closing numbers (#13) come next.

## Streaming (issue #36, 2026-09-25)

The city's geometry no longer has to fit in VRAM. Every mesh is cut into **128 KiB pages
of clusters** (7 868 for the city, 983 MiB), which stay in the cache files. The GPU keeps a
**pool of page slots** and a page table, and the cut through the LOD DAG follows whatever
is resident. How it works is in [D-025](../DECISIONS.md) and `forge_render::streaming`:
- **Pages:** a cluster's own vertices (16 bytes each, packed on a grid since #218) and its triangles; a DAG group never spans
  two pages; the roots' pages always resident.
- **The cut:** a cluster draws when its page is resident, its parent is too coarse, and it
  is fine enough or its children's page is absent. What is missing costs detail, never a
  piece of surface.
- **The loop:** the culls write each page's need (pixels of error it takes away); an I/O
  thread reads the neediest absent pages; a `streaming/upload` pass copies up to 64 a
  frame into free slots or over the least-needed leaves of the resident set.

The overlay (F1) has the group `streaming` (the upload pass) and a counter line: pages
resident, wanted, requested, reading, uploaded and evicted this frame.

**The start view** (#121, D-025). Since 2026-10-01 the scene loads the pages of its first
view's cut before the first frame: 473 pages (59 MiB), worked out in 63 ms over the placed
instances and read in 44 ms. The view no longer settles over 39 frames from the roots: it is
sharp from the first frame and reads nothing more while the camera stays. The auto software
raster then switches on from the start, as in the resident scene ("Auto software raster"
below).

| streamed (1600×900, LOD 1 px) | pool | resident | GPU per frame | geometry |
|---|---|---|---|---|
| every page resident (`--stream-pool 0`) | — | 7 868 pages | 1.05 ms | 1 160 MiB |
| the south edge, default | 512 MiB | 395 pages (49 MiB), settled after 39 frames (44 ms) from the roots alone | 1.12 ms | 689 MiB |
| the orbit | 512 MiB | 620 pages | 1.56 ms | 689 MiB |
| the flight at 300 m/s (`--fly`) | 512 MiB | 540–640 pages | 1.18 ms | 689 MiB |
| the same flight | 48 MiB | 384 of 384 slots, 0–1.6 pages uploaded a frame at 60 Hz | 1.18 ms | 225 MiB |

- **What streaming costs.** The streamed cull runs 0.26 ms a pass against 0.23. Coarser
  levels stay in the LOD window, since they may have to stand in for absent children, and
  every cluster checks its pages. It is a separate pipeline, so a resident scene does not
  carry that code. The CPU spends about 0.03 ms a frame on residency: needs for 7 868
  pages, placements, requests.
- **No holes.** `imgdiff --background-at` counts the pixels that show the sky in one image
  but not in the other, and those inside the other image's surfaces. Flight frames 300 and
  900 (`--fixed-step`, so about 16 times faster than real time against the streamer's
  clock) give these results:
  - 512 and 48 MiB pools: 0 pixels apart from the resident frames.
  - 24 and 16 MiB pools, too small for the cut: about 30 % of pixels differ. The distant
    buildings are drawn as their coarse root boxes, and 17–41 sky pixels appear where the
    resident image had rooftop units and window reveals on the skyline. None show through
    a surface.
- **Captures.** With every page resident, the city and every other demo draw the same
  pixels as the paged format did before streaming. A streamed capture can differ by a few
  hundred pixels (the orbit at frame 120: 466), all one LOD level coarser where a page
  arrived a frame late. The golden captures of the city therefore use `--stream-pool 0`.
  The island's capture views stream from their start view (#121), which a fixed view
  never reads past.
- **Auto software raster.** A streamed start was coarse, so the dense-triangle count stayed
  under the auto mode's switch-on threshold and the static view stayed in hardware
  (0.20 ms against 0.16 + 0.03). Since the start view (#121) it starts sharp and switches on,
  as the resident scene does: the frame 1.82 → 1.85 ms in today's build (meshlet pass 1
  0.253 → 0.205, the software raster 0.067 and its merge 0.04 more).

## The props (issue #34, 2026-09-24)

`forge_geom::city` generates twenty props: ten buildings, two towers, three boulders, two
rubble piles, and a column, a fountain and a lamp post turned on a lathe. Together they hold
**25.8 M triangles in 612 k clusters** (both at full detail).

- **Buildings.** A building is a closed box whose faces are dense grids, 7 to 11 cm per
  cell, cut to the triangle target. The grids are displaced along the face normal into a
  facade:
  - flush corner pilasters and a plinth;
  - shop fronts on the ground floor;
  - a ledge at every floor line;
  - recessed windows with bevelled reveals in regular bays;
  - a cornice under the roof line.

  The face edges never move, so the box stays closed (a test checks every edge has its
  twin). Boxy units on the roof are placed from the building's seed.
- **Boulders and rubble.** The asteroid generator, flattened and sunk into the ground.
- **Lathed props.** A profile polyline resampled evenly and revolved, with optional
  flutes. Where the profile meets the axis there is one vertex and a fan of triangles: a
  ring of copies there made degenerate triangles, which stalled the simplifier and left
  the column and the fountain with 25 and 35 roots.

**Cooking with the normals.** With geometric error alone, the coarse levels of a facade
dropped its windows while they were still several pixels wide. A recess is 25 cm deep, and
that is all the error the simplifier saw. The vertices left behind kept normals that no
longer matched the surface, so the facades smeared at a distance. Hard-surface props
therefore add their normals to the simplification error (`CookOptions::normal_weight`):
- buildings count a 90° turn of the normal like about a metre;
- lathes count half that;
- rocks count geometry alone, like the ballad's asteroids.

At 1 px, the gallery's LOD view and its full-detail view now differ by 1 % of their pixels,
all of them sub-pixel window edges.

| prop | triangles | clusters | levels | roots | fill | cook ms | cached ms | file MB |
|---|---|---|---|---|---|---|---|---|
| house-narrow | 517 k | 12 096 | 14 | 2 | 0.69 | 890 | 9 | 15.7 |
| house-wide | 632 k | 14 778 | 14 | 2 | 0.69 | 1 055 | 14 | 19.2 |
| corner-block | 1 219 k | 28 584 | 15 | 2 | 0.69 | 2 043 | 35 | 36.9 |
| terrace | 828 k | 19 331 | 16 | 2 | 0.69 | 1 640 | 27 | 25.1 |
| apartments | 1 515 k | 35 549 | 15 | 1 | 0.69 | 2 887 | 32 | 45.9 |
| office | 2 032 k | 47 570 | 15 | 3 | 0.69 | 3 975 | 44 | 61.6 |
| hotel | 2 225 k | 52 203 | 16 | 2 | 0.69 | 4 449 | 48 | 67.5 |
| warehouse | 1 005 k | 23 431 | 14 | 2 | 0.69 | 1 930 | 31 | 30.4 |
| school | 926 k | 21 649 | 14 | 3 | 0.69 | 1 807 | 29 | 28.0 |
| clinic | 614 k | 14 370 | 14 | 2 | 0.69 | 1 014 | 15 | 18.6 |
| tower-slim | 2 832 k | 66 410 | 16 | 2 | 0.69 | 5 444 | 79 | 85.9 |
| tower-wide | 3 021 k | 70 975 | 16 | 2 | 0.69 | 5 771 | 88 | 91.6 |
| boulder-1 | 529 k | 12 638 | 14 | 1 | 0.67 | 1 043 | 15 | 16.1 |
| boulder-2 | 750 k | 17 887 | 14 | 1 | 0.68 | 1 386 | 21 | 22.8 |
| boulder-3 | 504 k | 12 020 | 13 | 1 | 0.68 | 812 | 14 | 15.4 |
| rubble-1 | 560 k | 13 337 | 16 | 3 | 0.68 | 873 | 15 | 17.0 |
| rubble-2 | 871 k | 20 792 | 16 | 2 | 0.68 | 1 422 | 21 | 26.5 |
| column | 1 839 k | 44 750 | 15 | 1 | 0.66 | 3 130 | 53 | 56.3 |
| fountain | 2 794 k | 68 656 | 16 | 1 | 0.66 | 4 530 | 76 | 85.8 |
| lamp-post | 612 k | 15 143 | 14 | 1 | 0.65 | 950 | 12 | 18.8 |

Reading the table:
- **Roots** are clusters no coarser level replaces: 1 when the DAG simplified the prop down
  to a single cluster; 2–3 when a group stalled near the top, usually one per disconnected
  part.
- **Fill** is the mean triangles per cluster over the maximum of 124: meshoptimizer's
  64-vertex limit keeps clusters near 85 triangles.
- **Cooking** takes 47 s of CPU, **9.2 s** on the job system. Before issue #34's DAG fix
  (`docs/demos/meshlets.md`, "Cooking a DAG in seconds"), the 3 M-triangle props alone would
  have taken over eight minutes each.
- **From the cache**, the twenty load in **0.54 s** (0.70 s of CPU, about 1.4 GB/s).

**The cache.**
- **Location:** `cache/meshes/<name>-<key>.fmesh` (`mesh-cache/` before #213), git-ignored, 749 MB for the set.
- **Key:** a hash of the prop's parameters, its cook options and `COOK_VERSION`.
- **Contents:** a small header, then the cooked arrays as they lie in memory. Since #215 the
  pages are packed one by one (LZ4, on their 16-byte records' planes when that is smaller),
  behind a table of their lengths and codecs.
- **Writing:** into a temporary file, renamed into place. A new cook removes that prop's
  files under older keys.
- **Mismatches:** a file whose key, version or size does not match is cooked again.

Since #36 the cache holds cluster pages: the header and the cluster records, then the
pages (from a 4 KiB boundary until #215 packed them), read one at a time by the streamer. It is still the demo's
cache, not the engine's asset format: D-018's container comes later (the vertices are packed since #218).

**GPU:**
- The gallery overview draws in **0.12 ms** at 1 px LOD, against 0.71 ms at full detail
  (`--no-lod`).
- Close-ups (`--focus corner-block`, `--focus fountain`) take 0.12–0.13 ms.
- 749 MiB of geometry in VRAM.

**Materials.** The props are shaded with the ballad's rock shading: per-instance tints, and
a fifth of the instances icy blue, which is why the fountain looks frozen. Materials come
with #20.
