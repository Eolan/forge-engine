# Forge — Where the time goes

The on-screen profiler (F1 in every demo) mirrored here at each checkpoint, with a verdict
per item: what is expensive, why, and how it gets attacked. The overlay is the live truth;
this page is the record and the discussion.

How it measures: GPU zones are timestamp queries written at pass boundaries
(`Commands::mark("group/name")`), read back two frames later, smoothed (8 % per frame); each
submission's first timestamp waits for the earlier work on its queue, so its first zone does
not absorb the previous frame's tail. Since #77 a frame runs on up to three queues (graphics,
async compute, transfer). A zone off the graphics queue carries its queue's name
(`gi/probe rays [compute]`) and measures time shared with the graphics work beside it, so it
reads longer than the same pass alone, and the zones no longer add up to the frame. The
frame's GPU time is its span, from the first timestamp on any queue to the last, starting at
the previous frame's last timestamp when its async work began earlier (#95: that part
overlaps the previous frame, whose time already counts it). CPU zones are wall-clock spans of the main-thread frame loop. Frames overlap on
the GPU (two in flight), so the per-pass sum can exceed the wall-clock frame: the frame time
is the truth, the zones are the split. With `--features profiling` the same GPU zones appear
in Tracy's GPU timeline next to the CPU zones. At exit every demo logs the GPU zones (`gpu:`)
and the CPU zones (`cpu:`) averaged over the whole run, unsmoothed, and the memory counters.
Since 2026-11-21 it also logs the run's frames by their GPU time (`gpu frames:`): the median, the
99th percentile, the worst frame with its number, and how many frames took over twice the
median. A mean hides a hitch: one frame of 30 ms in a hundred of 2 ms moves it to 2.28.

Machine: RTX 5070 Ti, driver 617.14, 1600×900, 2026-09-24 (shading rows updated 2026-09-25, #20).

Since 2026-10-18 (#277), the shading's and TAA's passes compile with `-fp-mode precise`, so a run
repeats to the bit. They have no fused multiply-adds, which NVIDIA's driver used one way or the
other from run to run. Best of three:
- the dominoes' `shading/standard`: 0.373 → 0.383 ms;
- their frame: 1.94 → 2.06 ms;
- the island's frame: 2.27 → 2.31 ms.

The times quoted from before this were with fused multiply-adds.

## `asteroids` — the ballad with the planet's atmosphere (frame 400, LOD 1 px, TAA on, ACES, overlay in full mode)

Frame **0.36 ms** (2 746 fps), p50 0.35, p99 0.64; over a 20 000-frame scripted run without
the overlay the GPU averages **0.326 ms** along the path (0.322 through the task shader the
same day, 0.360 through the indirect-count fallback; 0.325 before issue #5, 0.315 before
the atmosphere, 0.30 before the exposure histogram, 0.27 with the rocks shaded in the mesh
passes, 0.33 with the sky drawn first, 0.34 before the graph) and 0.34 ms facing the planet
(`--look`). GPU zones sum to 0.36 ms with the overlay and the capture copy in the frame;
CPU main thread 0.18 ms of work (record 0.08, submit + present 0.10; the exit log's `cpu:`
line over 20 000 frames). Issue #21 moved the meshlet statistics into device memory, copied
into a host-cached readback, and declared that read and the capture's as host reads in the
graph: record 0.076–0.079 ms before, 0.078–0.079 after (meshlets 0.047–0.049 both). Every zone below is a
graph pass; the graph's own counters are the first line of the COUNTERS block, the
exposure (EV100, target, compensation, curve) the last.

| Subject | Zone | ms | share of GPU | Verdict |
|---|---|---|---|---|
| geometry | meshlet pass 1 (visible last frame) | 0.04 | 12 % | 7–8 k clusters, 0.5 M triangles, positions and a 32-bit id only (0.06 while the task shader culled inside it). Through the indirect-count fallback: 0.07. |
| geometry | cluster cull 1 / cluster cull 2 (occlusion) | 0.02 / 0.02 | 5 % each | Compute since issue #5: LOD selection, frustum, normal cone and the depth pyramids (the previous frame's in both, this frame's in the second, since issue #33), appending the survivors in a fixed order (a prefix sum over workgroups, so the image does not depend on timing). The same list feeds both paths. |
| geometry | instance cull | 0.02 | 5 % | One thread per instance: frustum, per-level LOD window, work-list append in instance order. At this size the timestamps' own granularity shows. |
| geometry | depth pyramid | 0.02 | 7 % | Eleven graph passes, one zone. Negligible; stays. |
| geometry | meshlet pass 2 (newly visible) | 0.01 | 2 % | Almost nothing becomes newly visible per frame at 1 px. |
| shading | standard / ice | 0.035 / 0.011 | 13 % | By material class since #20 (D-026): the standard pass covers the target, shades the rock, writes nothing where the sky goes and lists the 8×8 tiles holding ice; the ice pass shades those. 0.024 as one resolve; the split costs 0.02 ms here and keeps each class's code (and registers) to its own pixels as shading grows. |
| sky | starfield + planet | 0.11 (0.14–0.16 with the planet in view) | 30 % | **Still the largest single item.** Drawn after the rocks with a depth test, so its noise runs only on the uncovered pixels. Since #8 the planet is a ground under Earth's air, marched per pixel in 16 segments through Hillaire's tables (D-023); pixels outside the atmosphere's cone skip it, so the planet costs only where it is: +0.01 ms out of view, +0.04–0.06 in view, 0.31 ms for a planet filling the screen. The planet-view table (#26) turns that into a lookup. The tables themselves are built once (`sky/atmosphere tables`, first frame only). |
| exposure | luminance histogram | 0.02 | 7 % | Four passes in one zone: clear 1 KB, count every pixel into 256 log2 bins (shared-memory atomics, one global atomic per non-empty bin and group), copy to the slot's cached readback, host read. Could meter a quarter-resolution image if it ever matters; it does not now. |
| temporal | motion / TAA resolve | 0.01 / 0.05 | 16 % | The resolve rescales the history by the exposure ratio and writes the display image through the tone curve in the same pass: the curve is free. DLSS replaces the resolve on NVIDIA. |
| app | overlay / present | 0.01 / 0.00 | 3 % | The profiler itself; the present transition is free. |
| cpu | record / submit + present | 0.10 / 0.10 | — | Record includes compiling the graph (26 passes, 49 barriers) and the exposure update (a 256-bin walk). At 3 000 fps the driver's submit and present are a third of the frame; a render thread and fewer, larger submissions fix that when it matters. |
| cpu | wait for GPU (frame slot) | 0.15 | — | The frame is GPU-bound: the main thread's 0.20 ms of work finishes first and waits for the slot. |

**Since this table (2026-09-25):**
- Bloom (#44, `post/bloom` 0.04 ms) brought the 1500-frame average from 0.337 to 0.387 ms.
- The textured rock and the sun's ray-traced shadows (#46, D-029) bring it to 0.444 ms
  (0.393 with both off, the same build). `shading/standard` goes 0.041 → 0.078 ms, half for
  the textures and half for the rays, and `shading/ice` 0.010 → 0.016 ms.
- The structures are built once at start: 267 k BLAS triangles in 8 ms, the TLAS in 1 ms,
  16 MiB in all.
- GTAO on the fill (#55, D-030) brings it to 0.554 ms: 0.085 ms of passes. The mirror-ray
  code of the city (#50) had raised `shading/standard` to 0.095 ms without AO; since #52 moved
  it to a pass of its own, 0.082 ms, and the ballad takes 0.540 ms (0.448 without AO).
- The belt's dust (#58, D-032) adds 0.105 ms: 0.538 → 0.644 ms. `dust/light` takes 0.073 of it,
  one shadow ray per froxel.
- Translucent ice (#59, D-033): `shading/ice` 0.018 → 0.065 ms, 0.694 ms in all.
- The rock chunks (#60) simplify better than the round rocks: 0.709 → 0.665 ms over 600 frames.
- Ice of three densities (#61): no measurable cost, `shading/ice` 0.056–0.058 ms either way.
- The denser belt (#23): 10 000 asteroids in 28 shapes, 0.665 → 0.808 ms. The shapes cost nothing measurable;
  the extra asteroids add shading, dust shadow rays and geometry.
- The weathered crust (#62): its sections add seams, 12.6 → 13.2 M cluster slots, and no
  measurable GPU time (0.831–0.837 ms with and without, alternating runs).
- The ice blocks (#63): 42 meshes, the build 1.8 → 2.4 s; the GPU 0.815 → 0.80 ms, as the smoother blocks
  simplify better.
- At 1440p (`--width 2560 --height 1440`, since tonight's last commit) the whole ballad takes
  1.63 ms over 600 frames, against 0.80 ms at 1600 × 900: every system on, 10 000 asteroids.
- The LOD pops (#65): the chunks weigh their normals when cooked, and keep their shading detail
  until it is under a pixel.
  - Per frame at 1600 × 900: 10 k → 122 k clusters and 0.57 → 8.9 M triangles.
  - The software rasteriser now runs in auto mode: 107 k clusters in 0.20 ms.
  - The cluster culls go 0.02 → 0.14 ms each.
  - In all: 0.795 → 1.30 ms at 1600 × 900, and 1.75 → 2.63 ms at 1440p (alternating runs,
    1500 frames each).
- Hex-tiling the rock's texture (#66): nine samples per texture instead of three.
  `shading/standard` 0.133 → 0.171 ms, and 1.29 → 1.33 ms in all at 1600 × 900.
- Pass 2 rasterises its dense clusters in software too (#30), so occlusion changes no pixel.
  `meshlet pass 2` 0.014 → 0.007 ms, `software raster 2` 0.008 and the second merge 0.009.
  In all: 1.356 ms before and after at 1600 × 900, 2.750 → 2.783 ms at 1440p (the second
  merge), and 5.98 → 5.64 ms at full detail.
- Pass 2 merges by rectangles, one per software cluster (#32): the merge zone 0.058 → 0.039 ms
  at 1440p (2.735 → 2.721 ms in all) and 0.024 → 0.020 ms at 1600 × 900.
- The planet-view table (#26): a planet seen from space is two fetches from a table instead
  of a 16-segment march per pixel, and the stars are no longer worked out behind its ground.
  The sky pass facing a 50° planet goes 0.333 → 0.105 ms, and facing the ballad's 18° planet
  0.159 → 0.132. Along the path it stays 0.117 ms.
- ACES 2.0 (#76), per curve at 1440p (1500 frames, three alternating runs each), in
  `temporal/TAA resolve`:

  | Curve | TAA resolve (ms) |
  |---|---|
  | ACES fit | 0.155–0.158 |
  | AgX | 0.161–0.165 |
  | ACES 2.0, baked table (2 fetches) | 0.163–0.169 |
  | ACES 2.0, per pixel (reference) | 0.253–0.260 |

  The bench's `post/display transform` at 1600 × 900 takes 0.011 ms with the ACES fit,
  0.013 with the table and 0.055 per pixel.
- The HDR output (#94), ACES 2.0's 1000-nit table in HDR10 against SDR, the ballad's flight
  (600 frames, three alternating rounds): `temporal/TAA resolve` 0.173–0.177 → 0.182–0.187 ms
  at 1440p and 0.056–0.057 → 0.060 at 1600 × 900, the PQ encoding and its dither. The
  off-screen mode adds `post/hdr preview`, 0.038–0.042 ms at 1440p and 0.014 at 1600 × 900;
  its frame 2.616–2.648 → 2.659–2.714 ms at 1440p. Each HDR preset's table is baked once per
  process, 10–15 ms.
- TAA's sharpening (D-045, RCAS on by default at half a stop), the sharpness room at 1600 × 900
  (59 frames): `temporal/sharpen` 0.073 ms, and `temporal/TAA resolve` 0.055 → 0.046 ms
  without its display output. That is +0.06 ms in all; the pass tone-maps the five pixels of
  its cross. DLAA, for comparison, takes 0.48 ms.
- DLAA by default where it runs (D-045), the same room: `temporal/DLSS` 0.463 ms, then
  `post/display transform` 0.020 with bloom mixed in (`post/bloom` 0.041, as under TAA).
- A scene's own grading table (D-100, `r.tonemap lut`: LogC v3, then two fetches of a 32³ strip),
  the private district's benchmark path at 2560 × 1440 under DLSS Quality, two runs each way:
  `post/display transform` 0.039 / 0.037 ms against 0.044 / 0.040 with AgX punchy.
- FSR 3.1 at the output's size (D-070, `--set r.aa=fsr`), the city at 1600 × 900: its eight
  passes 0.31 ms against `temporal/DLSS`'s 0.63 ms. They are `temporal/FSR accumulate` 0.131,
  `shading pyramid` 0.045, `reactivity` 0.041, `luma instability` 0.029, `inputs` 0.025,
  `clear` 0.018, `luma pyramid` 0.011 and `shading change` 0.006. In the ballad, the planet,
  the lab and the island they total 0.31–0.35 ms. On this machine's AMD iGPU (RDNA 2), where
  FSR is the default, the ballad's eight passes take 18.4 ms of a 128 ms frame: `accumulate`
  8.3, `shading pyramid` 3.4, `reactivity` 3.0 and `inputs` 2.0.
- FSR's upscaling modes (D-070), the ballad's frame 600 at 1600 × 900:
  - FSR's passes total 0.37 ms native, 0.25 at Quality, 0.23 at Balanced and Performance, and
    0.21 at Ultra Performance.
  - DLSS's cost 0.51–0.52 ms in every mode.
  - The frame takes 1.96 → 1.40 → 1.39 → 1.29 → 1.16 ms under FSR, and 1.79 → 1.70 → 1.62 →
    1.46 ms under DLSS from Quality down (DLAA 2.22).
  - The textures' mip bias costs nothing measurable (a multiply in the resolve).
- RCAS after FSR (D-070, on by default): `temporal/FSR sharpen` 0.015–0.023 ms at 1600 × 900
  in the city. On the AMD iGPU (RDNA 2), the ballad: 1.31 ms, FSR 19.4 ms in all of 135 ms.
  The city there: a 305 ms frame, `gi/probe rays` 115 ms, FSR 18.8 ms.
- AMD's FSR through its DLLs (D-082, the default under `r.aa=fsr` wherever the system has them: their FSR 3.1.6
  where no FSR 4 is offered), RCAS on in both, the city's 121 frames at 1600 × 900: `temporal/FSR (AMD)` 0.288 ms
  against Forge's nine FSR passes' 0.317 (accumulate 0.127). On the AMD iGPU (RDNA 2), 60
  frames: 14.2 ms against Forge's 18.7 (accumulate 8.1). FSR 4 itself is unmeasured (no
  RX 6000–9000 here, #67); AMD's table gives 0.35 ms at 1080p on an RX 9070 XT.
- TAA's history through Lanczos-3 (D-045), the same room: `temporal/TAA resolve` 0.047 →
  0.077 ms, 36 texel loads in place of 5 bilinear fetches.
- TAA's motion vectors and resolve as compute passes (#161, so the serial frame repeats), the
  same room (60 frames, two runs): `temporal/TAA resolve` 0.077 → 0.079–0.082 ms,
  `temporal/sharpen` 0.072, `temporal/motion vectors` 0.012. In the ballad at 1600 × 900: the
  resolve 0.086, the sharpening 0.056, the motion 0.014–0.016. Unsharpened, the pass that shows
  the history is `temporal/show`.
- The scene behind the tank's water through a TAA of its own (#156): `liquid/scene TAA`
  0.079 ms and `liquid/scene copy` 0.013 ms at 1600 × 900.
- TAA's resolve and sharpening removed (D-070, 2026-10-18): the `temporal/TAA resolve`,
  `temporal/sharpen`, `temporal/show` and `liquid/scene TAA` above are history. The tank's scene
  now goes through an FSR of its own, `liquid/scene FSR …` 0.30 ms in all at 1600 × 900
  (`accumulate` 0.129, `shading pyramid` 0.047, `reactivity` 0.040). With the anti-aliasing off,
  the display pass shows the frame (`post/display transform`).
- SSAA 2 × 2 for screenshots (D-045, `--ssaa`): the city's frame 2.363 → 5.134 ms at
  1600 × 900 (the frame drawn at 3200 × 1800), `post/ssaa` 0.021 ms.
- MaxCLL and MaxFALL from the frame shown (#125), in every HDR mode: `post/hdr metadata
  histogram` takes 0.033–0.038 ms at 1440p and 0.015–0.016 at 1600 × 900 (the ballad, three
  runs), about what the exposure histogram costs. The first kernel, a thread per pixel with
  the largest signal kept by a shared atomic, took 0.048–0.051 ms. A 2 × 2 quad per thread (a
  quad of one bin counted with one atomic, a wave of them with one) and the largest reduced
  over the wave first took it to 0.033. Sixteen pixels per thread were slower again (0.045). The calibration page
  (`app/hdr calibration`) takes 0.029 ms at 1440p while it is open, and the meter rests then.
- Pass 2's cluster cull over pass 1's rejects only (#92): pass 1 lists the 36 k clusters the
  previous pyramid hid, and pass 2 tests those alone. Cluster cull 2 goes 0.134 → 0.017 ms,
  cluster cull 1 0.139 → 0.167; in all 1.403 → 1.308 ms at 1600 × 900 and 2.82 → 2.67 ms at
  1440p (three alternating runs each).

The software rasteriser (issue #3) does not run in this frame. The ballad holds 0.08 M
triangles in dense clusters, and auto mode starts at 1.5 M. Forced on, the frame costs
0.374 ms against 0.364 forced off. At full detail (`--no-lod`) it halves the geometry:
4.37 → 2.02 ms.

Counters: graph 27 passes (with the overlay), 40 image + 10 memory barriers, transients 4
images, 32.8 MB requested in a 26.2 MB heap (the visibility buffer and the motion vectors
share 6.4 MB), 1 heap build, 0 retired; 3000 asteroids, 195 M leaf triangles, 28 k clusters
in the DAG tables, 4.6 M cluster slots; drawn 2 531 instances, 8 k meshlets, 0.63 M
triangles, mean LOD level 6.25; EV100 14.40 automatic, ACES, sun 128 klux.

**The road here (same frame):** full detail 5.5 ms → DAG with the old dispatch 4.1 ms →
exact task tables 1.09 ms → instance cull pass 0.34 ms → render graph 0.33 ms (the same
work; the graph is about correctness and structure, not speed) → sky drawn last 0.28 ms →
resolve straight into the swapchain 0.27 ms → visibility buffer 0.30 ms → physical light,
histogram exposure and tone curves 0.30–0.31 ms (structure again: the image is now a
function of light in lux, a camera value and a curve) → the planet under a physical
atmosphere 0.325 ms (0.34 facing it) → culling in compute, appending in a fixed order, drawn by
mesh shaders 0.326 ms (issue #5; the task shader 0.322 the same day, the indirect-count
fallback 0.360) → the software rasteriser for dense clusters, off here by its own measure
(0.346 → 0.350 ms, noise; issue #3). The rendering stays pixel-identical
to brute force at every step of the A/B harness, and the golden captures of the three
curves are bit-identical from run to run.

**Priority list from these numbers:** (1) nothing in this frame is worth another pass on
its own: the sky's 0.11 ms is the starfield's per-pixel price, the planet adds 0.04–0.06
when in view and #26 would take most of that back; (2) the resolve is where shading cost will grow, and material classification (#20)
keeps that growth per material; (3) the CPU submit/present path only when a real scene
makes it visible; (4) geometry is done until triangle counts rise again, and when they do the
software rasteriser takes the dense clusters by itself (full detail 2× faster); (5) DLSS stays
optional (below): its 0.45 ms only pays in a heavier scene.

### The same frame with DLSS (`--features dlss`, U; issue #8)

| anti-aliasing | drawn at | GPU per frame | geometry | sky | temporal | post | Verdict |
|---|---|---|---|---|---|---|---|
| TAA (Streamline build) | 1600×900 | 0.333 ms | 0.14 | 0.10 | 0.06 (motion 0.01, resolve 0.05) | — | The default. |
| DLAA | 1600×900 | 0.768 ms | 0.14 | 0.10 | 0.47 (DLSS 0.46) | 0.01 | DLSS at native size: the best image here, 0.44 ms more. |
| DLSS Quality | 1067×600 | 0.690 ms | 0.11 | 0.06 | 0.46 (DLSS 0.45) | 0.01 | The scene saves about 0.1 ms; DLSS costs 0.40 ms more than the TAA resolve. |
| DLSS Performance | 800×450 | 0.646 ms | 0.10 | 0.05 | 0.46 (DLSS 0.45) | 0.01 | |
| DLSS Ultra Performance | 533×300 | 0.600 ms | 0.09 | 0.03 | 0.44 (DLSS 0.43) | 0.01 | |

GPU per frame: path averages of 6000-frame runs; zones: F1 at frame 1200. **Verdict:**
the DLSS pass costs what the output costs (0.43–0.46 ms at 1600×900 whatever the input
size), so it cannot pay in a 0.33 ms scene. It pays once the native frame costs about
0.5 ms more than the frame at the input size: the million-instance city at 1440p (#13) is
where to measure that. The LOD error is scaled to output pixels, so every mode draws the
same 0.56 M triangles and the geometry passes shrink only with the pixel count. Streamline
adds about 0.07 ms of CPU to recording (0.17 against 0.10).

## `city-blocks` — a million instances (issues #33–#37 and #36, the city from its south edge)

GPU **1.12 ms** for 1 000 001 instances (a 4 km terrain; 2 304 buildings, 9 600 lamp
posts, 180 plaza props and 988 k rocks placed by a compute pass), streamed through a
512 MiB pool of which the view keeps 49 MiB: 48 k clusters and 3.32 M triangles drawn.
- **Before:** 4.96 ms before #37 packed far instances' roots 32 to a cluster-cull item.
- **Every page resident** (`--stream-pool 0`): 1.05 ms, with 1 160 MiB of geometry
  against 689.
- **CPU:** 0.25 ms of work, the rest waiting for the GPU.

| Subject | Zone | ms | share | Verdict |
|---|---|---|---|---|
| geometry | instance cull | 0.31 | 27 % | A thread per instance, a million of them, no hierarchy: cells would skip whole hills (#38). It was 0.54 before it stopped writing 526 k work items. |
| geometry | cluster cull 1 / 2 | 0.26 / 0.27 | 47 % | 30 k work items and 791 k roots (25 k items) for 48 k drawn clusters: most rocks are hidden behind the hills or the buildings, which instance occlusion would drop before any work (#38). They were 2.0 and 2.1 ms; the streamed cut adds 0.03 each (0.23 with every page resident). |
| geometry | meshlet pass 1 | 0.20 | 18 % | 3.3 M triangles in hardware: a streamed start is coarse and leaves the auto software raster off (0.16 + 0.03 with it). |
| shading | standard | 0.10 | 8 % | Textured since #20 (D-026): brick, concrete, plaster, glass, grass and rock rows, two triplanar textures and an anti-tiling noise per pixel (0.05 untextured). No ice in the city, so the ice pass dispatches nothing. |
| streaming | upload | 0.00 | 0 % | Nothing to upload once the view has settled (39 frames). The flight at 300 m/s uploads 0–1.6 pages a frame. |

**The start view** (#121, 2026-10-01). The scene loads its first view's pages before the first
frame (473 pages, 59 MiB; 63 ms to work out over the placed instances, 44 ms to read and copy),
so the view is sharp from frame 0 and never uploads. A sharp start switches the auto software
raster on, as with every page resident, where the coarse start had kept it off: the south edge
1.823 → 1.850 ms in today's build (three rounds each against the previous commit; meshlet
pass 1 0.253 → 0.205, the software raster 0.067 and its merge 0.04 more). The orbit, the flight
and the resident city are unchanged. The island's views are unchanged (1.588 ms both ways at
its first view; with water its cluster cull 1 reads 0.008 ms more under the water's async
compute, without it 0.004 less).

**At 1440p with TAA** (#13) the flight at 300 m/s takes 1.64 ms of GPU, its worst frame
2.58 ms against the 8.33 of the 120 fps target; the south edge 1.58 ms, the orbit 2.19.
With the textured materials of #20 the flight takes 1.79 ms (shading 0.09 → 0.22), and
1.83 ms with the glass windows of #41 (D-027); the south edge 1.47 ms, its culls 0.36 and 0.38
(the windows keep the far buildings' cut a little finer: 58 k clusters instead of 50 k).
With the streets of #42 (D-028: `shading/layered` 0.03–0.05 ms) the flight takes 1.87 ms.
Under the sky of #43 (`sky/*` 0.05 ms at 900p, the compose 0.055 at 1440p) it takes 1.94 ms.
With bloom (#44, `post/bloom` 0.08 ms at 1440p) it takes 2.02 ms.
With the sun's ray-traced shadows (#45, D-029: about 0.14 ms of rays at 1440p) it takes 2.19 ms.
With the sky's light (#47: `sky/irradiance` 0.016 ms, shading unchanged) it takes 2.20 ms.
With its ambient occlusion (#48, D-030: `ao/*` 0.25 ms at 1440p) it takes 2.46 ms.
With the sky's reflection (#49, D-031: 0.03 ms of shading) it takes 2.50 ms.
With the mirror rays in the glass (#50: 0.09 ms of rays, 0.03–0.07 ms of registers across the
resolve) it takes 2.66 ms.
With soft shadows (#54: 0.02 ms) it takes 2.67 ms.
With the mirror rays moved to a pass of their own (#52: the resolve 0.523 → 0.376 ms, the
rays 0.098 ms) it takes 2.61 ms.
With the probes (#53, D-036: `gi/probe *` 0.41 ms, their sampling 0.37 ms across the resolve
and the mirror rays) it takes 3.68 ms, against 2.91 ms in the same runs without them (these
runs are 3000 frames of the loop). Its worst frames take 3.94 ms. On the static south view the
probes cost 0.77 ms at 1600 × 900 (1.83 → 2.60) and 1.05 ms at 1440p (3.06 → 4.10), of which
0.46 ms is the sampling. A pass of its own saves only 0.09 ms of it (#70, measured after #68):
the lookup's cost is its own work, not the resolve's registers.
Skipping the probes whose trilinear weight is under 5 % before their fetches, those up to 10 %
fading in (#70, 2026-10-04): the south view at 1440p 3.58 → 3.44–3.49 ms (`shading/standard`
0.805 → 0.71, 300 frames, alternating runs), the capture's ꟻLIP mean 0.008. At 2 % it saved
0.05 ms.
With the sky's reflection dimmed by the probes (#68: a second direction in their lookup,
`shading/standard` 0.67 → 0.80 ms) it takes 3.81 ms, against 3.66 ms in the same runs before;
the south view at 1440p 4.13 → 4.24 ms.
With instance occlusion (#38: the instances the previous pyramid hides skip pass 1, and a
second instance cull tests them against this frame's), the south view at 1600 × 900 goes
2.90 → 2.64 ms. Its culls go 1.13 → 0.87 ms (10 k roots tested instead of 791 k). The orbit
goes 3.13 → 3.03 ms; the flight, where auto leaves it off, is unchanged.
With cells of instances (#38: the table sorted along a Morton curve, a cell cull testing 64
instances at a time, and the terrain's work items written by a whole workgroup) the south
view goes 2.52 → 2.26 ms, the orbit 2.89 → 2.71, the flight 2.36 → 2.13. The instance culls
go 0.40 → 0.14 ms. The instance cull's old 0.31 ms was mostly one thread writing the
terrain's thousands of work items, not the million tests. The clears ahead of the culls now
have their own zone (`geometry/cull clears`, 0.008 ms).
With async compute (#77: the sky's tables and the probes' update on the compute queue, the
streaming copies on the transfer queue), measured against the build before in interleaved
runs (three each):

| View | before | async | `FORGE_ASYNC=0` |
|---|---|---|---|
| south view | 2.36 ms | 2.25 ms | 2.31 → 2.32 ms |
| orbit | 2.86 ms | 2.79 ms | 2.80 → 2.79 ms |
| flight | 2.23 ms | 2.15 ms | 2.21 → 2.21 ms |
| every page resident | 2.24 ms | 2.19 ms | 2.24 → 2.24 ms |

The serial column compares the two builds in a run of its own. The meshlets bench and the
ballad have no async pass and do not move (within 0.01 ms). The probes' zones read 0.60 →
1.35 ms and the geometry passes a third to a half longer, since they now share the GPU: the
frame's span is what shrank. The overlap is limited: the probes still wait for the previous
frame's resolve, which reads their atlases (#95).
Removing that wait (#95, 2026-09-30) gains nothing on the 5070 Ti. With the probe atlases and
state and the sky's tables double-buffered, frame N's probes and sky run during frame N−1's
resolve, TAA and post. The city then takes 2.06 → 2.13 ms south, 2.53 → 2.53 orbiting and
3.57 → 3.66 at 1440p (three runs each, alternating). Serially it takes 2.24 → 2.24,
2.66 → 2.63 and 3.85 → 3.75. The probe blend reads 0.34 → 0.72 ms and the resolve
(`shading/standard`) 0.35 → 0.55 ms: beside the resolve, the probes contend for the units the
geometry passes left idle. The change stays out of the engine, and its patch and numbers are
in `reports/2026-09-30-95/`. On the RTX 3080 (2026-10-11), the patch on its base changes the
frame time by −0.23 ms in the 900p south view (3.14 → 2.91), −0.04 in the 1440p south view
and +0.05 in the 1440p flight (5.04 → 5.09). There the GPU's measure reads 0.07 ms above the
frame time once the frames overlap. At that commit the serial frame is faster in three views
of four. On today's frame, the 3080's 1440p flight runs 7.65 ms async against 7.63 serial,
level. What stays is the frame's measure. A frame whose async work starts
during the previous one is timed from that frame's end, so the overlap is not counted twice
(the span read 3.90 ms for a 2.1 ms frame). Without overlap the number is the same.
On the laptop (RTX 5060 Laptop, 2026-12-23, #454) the async frame is the longer one: the village
at 600 m, 18:00, 1280 × 720, a frame's median over 300 frames, 20.95–21.30 ms async against
18.75–19.09 ms with `FORGE_ASYNC=0` on the map check's walk (three runs each) and 18.40–18.66
against 16.55–16.63 ms from the air (two each). The probes' rays read 8.75–9.00 ms on the
compute queue and 5.27–5.34 ms on the graphics queue alone (7.4–7.5 against 3.6–3.7 from the
air), their blend 2.8 against 2.07 ms: the graphics queue has only the occlusion to do beside
them. Not measured on the main machine with today's probes.
The frames after a streaming copy no longer wait for it again (#104, 2026-10-02). The graph
leaves out a wait its queue already made, so the flight's frames without a copy run one
compute batch and two graphics batches, where they ran three graphics batches. Over five
alternating runs of 6 000 frames, its CPU submit + present went 0.158–0.162 → 0.149–0.150 ms
and its GPU frame 1.873–1.881 → 1.870–1.873 ms. The first run of the new build was an
outlier at 0.164 and 1.890. The other views of `tools/timings.sh` do not move (within
0.01 ms).
With pass 2's cluster cull over pass 1's rejects only (#92: pass 1 lists the 80–160 k clusters
the previous pyramid hid, pass 2 tests those alone instead of walking pass 1's work again),
against the build before in alternating runs (three each; these runs measure the same build
0.1 ms faster than those of #77):

| View | before | after | cluster cull 2 | cluster cull 1 |
|---|---|---|---|---|
| south view | 2.16 ms | 1.96 ms | 0.278 → 0.033 | 0.308 → 0.351 |
| orbit | 2.71 ms | 2.44 ms | 0.341 → 0.034 | 0.530 → 0.557 |
| flight | 2.17 ms | 2.03 ms | 0.212 → 0.056 | 0.230 → 0.269 |
| every page resident | 2.21 ms | 2.05 ms | 0.272 → 0.032 | 0.258 → 0.302 |

Pass 1 pays 0.03–0.05 ms for its second ordered append.
With #93's instance record (2026-09-26: 80 bytes in cells of 1 km with a quaternion instead of a
96-byte world matrix; the cull builds each instance's pose once per cluster), against the
build before in alternating runs (three each, medians):

| View | before | after | cluster cull 1 |
|---|---|---|---|
| south view | 1.98 ms | 1.99 ms | 0.352 → 0.327 |
| orbit | 2.42 ms | 2.36 ms | 0.535 → 0.477 |
| flight | 1.96 ms | 1.94 ms | 0.254 → 0.255 |
| every page resident | 1.96 ms | 1.94 ms | 0.300 → 0.292 |

The meshlets bench (0.225, 0.143 ms orbiting, 1.33 → 1.32 at side 700) and the ballad (1.26
and 2.67–2.68 ms) do not move. Rebuilding the quaternion's matrix at each of a cluster's five
points instead made the streamed views slower under async compute (south 1.99 → 2.18 ms, cull
1 0.35 → 0.48) while their serial time did not move: the cull overlapped the probe rays worse.
With the probes' cadence (#103, 2026-09-30), a settled probe updates every other frame on its
turn, keeping the hysteresis squared, while new and young probes update every frame. Timed
against cadence 1 and 4 on one build, three rounds alternating (medians):

| View | cadence 1 | 2 (default) | 4 | probe rays, 1 → 2 → 4 |
|---|---|---|---|---|
| south view | 2.03 ms | 1.81 ms | 1.71 ms | 0.81 → 0.62 → 0.48 |
| orbit | 2.50 ms | 2.42 ms | 2.37 ms | 0.66 → 0.56 → 0.47 |
| flight | 2.06 ms | 1.96 ms | 1.91 ms | 0.60 → 0.50 → 0.42 |
| south view, 1440p | 3.46 ms | 3.23 ms | 3.20 ms | 0.97 → 0.71 → 0.55 |

- **Why less than half the rays' time:** the rays pass still runs every probe's young and
  fixed rays each frame. The blend's groups for probes waiting their turn return at once
  (0.32 → 0.29 ms south).
- **Stability** (a static camera, TAA on, pixels changing by more than two levels over 32
  frames): the south view 0.18 → 0.21 → 0.24 %, the street view 0.027 → 0.031 → 0.034 %.
- **The look** against cadence 1 at frame 600: ꟻLIP mean 0.006 at 2 and 0.008 at 4, the
  largest 0.10–0.11. The fixed-step flight at frames 300 and 900 gives the same (0.005–0.006,
  the largest 0.09–0.12), so there is no visible lag at speed.
- **The default was 2** (most of the gain for a small rise in the slow change) **until
  2026-10-16, and is 1 since:** in the city with the crowd about, a settled probe's bigger,
  rarer step re-lit a facade as people passed (1.2 % of a view's pixels between two captures,
  0.4 % at cadence 1; `docs/demos/city-blocks.md`, "The probes' cadence"). Cadence 1 costs
  0.18 ms on that street view (2.65 → 2.83 ms). `--probe-cadence 2` or 4 is there for a
  slower GPU.

With the mirror rays' history (#176, D-050, 2026-10-07): the default view at 1600 × 900, 600
frames, three runs each alternating with `--no-reflection-history`:
- `shading/reflections` 0.164 → 0.186–0.189 ms: the reprojection and the history's reads and
  write beside each ray;
- `shading/reflection history` (the clear of the image the rays write) 0.003 ms;
- the frame 2.67–2.69 → 2.69 ms (one run 2.78).

With a mirror's pixel keeping its own motion vector beside something nearer (D-050's amendment
of 2026-12-22, #354: the gulls' trails): the village's river from its level with the camera
sliding at 2 m/s, 1280 × 720, the laptop, 160 frames: `shading/reflections` 0.785 and 0.776 ms
before, 0.853 ms with it (up to 18 depth reads for a mirror's pixel in motion); with the camera
still it searches nothing, 0.745 ms.

With the mirror rays' hits read at their footprint (D-083, 2026-10-30: the hit's maps at its UV,
the level of the pixel's cone at the hit, where they took each map's average): the Bistro's
Exterior_2 view at 1600 × 900, `shading/reflections` 0.169 → 0.182 ms, the frame unchanged
within its runs (4.13–4.14 ms). The probes' rays keep the average.

**The slimes' jelly in every scene (#190, 2026-10-08).** The Tier 2 check at 4589dbb timed the
city 0.2–0.35 ms slower than the last milestone (4110732): the south view 2.63 → 2.84 ms, the
orbit 3.03 → 3.31, the flight 2.48 → 2.83, and the island 0.04 slower. The zones put it all in
the shading resolve (`shading/standard` 0.32 → 0.42 ms, `layered` 0.07 → 0.12, `reflections`
0.19 → 0.23), and builds in side trees in the jelly's tinted shadow (4a4515e, #180). The scene's
jelly flag read the whole material table, which the demo shares between its scenes and which
holds the slimes' rows. So every ray in the city was non-opaque and every lit pixel traced one
more for jelly. The jelly and cut-out flags now read only the rows the instances draw with: the
south view 2.59 ms, the orbit 3.01, the flight 2.47, the island 2.03 (the milestone's 2.61,
3.00, 2.45, 2.03), every image unchanged.

**Where it stands (2026-09-25, after #77 and #92):** the flight at 1440p takes 3.38 ms of GPU
(three runs of 3000 frames: 3.37–3.39), its p99 frame 3.8 ms against the 8.33 of the 120 fps
target; 2.6 ms without the probes. It was 3.81 ms after #68.
**On the RTX 3080 (#39, 2026-10-11, 471efdd, SIGMA on):** the same flight at 1440p takes
7.42–7.55 ms of GPU (two runs of 20 000 frames), its p99 frame 9.2 ms against the 16.67 of the
60 fps target; 8.32 ms through the fallback (p99 9.9). The zones by group: geometry 2.10,
shading 1.88, the sun's shadows 1.25 (SIGMA 0.79), TAA 0.95, the sky 0.51, AO 0.41; the probes
1.19 and the sky's tables 0.49 on the async queue. The ballad at 1440p takes 5.21 ms there.
Details in [city-blocks.md](demos/city-blocks.md), "On the RTX 3080".
**Priority:** nothing here needs work for either target. Cluster cull 1
(0.35 ms at the south view, 0.56 in the orbit) is now the largest geometry zone. Details in
[city-blocks.md](demos/city-blocks.md) and [meshlets.md](demos/meshlets.md).

## `city-blocks --island 7` — the island (#96, 2026-09-26)

The scene has three parts:
- the island: 8.4 M triangles at 8 m, streamed (drawn at 2 m since #106: 143 M triangles in 64
  tiles, "The ground in tiles" below);
- 300 000 rocks on its land (60 000 since #130, below);
- a flat sea plane with traced mirror rays.

No pass of its own; the city's passes at 1600 × 900, 3 000 frames:

| Zone | First view (the coast) | The whole island from the sea |
|---|---|---|
| **GPU in all** | **1.39 ms** (1.34 before hex tiling) | **1.08 ms** |
| gi/probe rays [compute] | 0.42 | 0.25 |
| gi/probe blend [compute] | 0.14 | 0.20 |
| shading/standard (the sea, the rocks) | 0.19 | 0.14 |
| shading/reflections (the sea's mirror rays) | 0.13 | 0.06 |
| shading/layered (the ground, hex-tiled) | 0.15 | 0.04 |
| geometry/software raster 1 (distant rocks) | 0.00 | 0.20 |
| geometry/cluster cull 1 | 0.06 | 0.09 |
| geometry/instance cull | 0.04 | 0.10 |

The probes are the largest part near the rocks. From the sea, the rocks go to the software
rasteriser. Before the rocks and the plane the island took 0.74 ms, and 0.84 ms at 4 m
([island.md](demos/island.md), "In the engine").

**The sea's cascades** (#105 step 1, 2026-09-30). The three FFT cascades, 256² each, are four
passes on the async compute queue. Measured before the surface drew them, without them and
with them, three runs each, from the coast view:

| | 1600 × 900 | 2560 × 1440 |
|---|---|---|
| without the waves | 1.27 ms | 2.38 ms |
| with them | 1.34 ms | 2.53 ms |
| water/fft-cols | 0.10 | 0.10 |
| water/fft-rows | 0.07 | 0.06 |
| water/evolve | 0.03 | 0.03 |
| water/derive | 0.02 | 0.01 |

- **The research's estimate:** 0.1–0.3 ms, hidden behind the geometry. They cost the frame
  0.07 ms at 900p and 0.15 ms at 1440p, where there is more graphics work to share with.
- **The lever:** the column pass reads every line with a stride of a whole row, where the row
  pass reads contiguously. A transpose through groupshared memory would make it coalesced.
- **The cascades' memory:** 12 MiB.

**The sea's surface** (#105 step 2, `--water`, 2026-09-30). The cascades gain mip chains
(`water/mips`), and the sea is drawn by `water/scene-copy` and `water/surface` in place of the
stand-in plane. Three runs each, medians:

| View | stand-in | water | water/surface | the compute chain |
|---|---|---|---|---|
| coast, 1600 × 900 | 1.26 ms | 1.43 ms | 0.07 | 0.22 |
| from the sea, 1600 × 900 | 1.11 ms | 1.32 ms | 0.09 | 0.26 |
| coast, 2560 × 1440 | 2.38 ms | 2.66 ms | 0.12 | 0.25 |

The stand-in's traced reflections (0.13 ms) go with it. Its frame-to-frame stability is in
[island.md](demos/island.md), "The surface".

**The island in the water** (#105 step 3, 2026-09-30). The surface writes a mirror ray request
per pixel, and `water/reflections` traces them against the TLAS (one thread a pixel, the hit
lit through a shadow ray and the probes). Three runs each, alternating: the previous commit, this
one with the rays off (**Y**), and with them.

| View | previous commit | rays off | rays on | water/reflections |
|---|---|---|---|---|
| coast, 1600 × 900 | 1.47 ms | 1.56 ms | 1.64 ms | 0.17 |
| from the sea, 1600 × 900 | 1.44 ms | 1.40 ms | 1.44 ms | 0.09 |
| coast, 2560 × 1440 | | 2.76 ms | 3.19 ms | 0.43 |

- **The request target** costs `water/surface` at most 0.003 ms. The frames with the rays
  off scatter on both sides of the previous commit's: these views vary by about ±0.07 ms from
  run to run (the GPU's clock moves every zone together).
- **The rays** cost what their zone says: they grow with the water's pixels (0.43 ms for about
  1.8 M at 1440p). The stand-in's rays took 0.13 ms at the coast, over a flat mirror whose
  rays stay coherent; the waves scatter them.
- **Step 2's numbers** (1.43 and 1.32 ms) were taken on a quieter GPU: the same build measures
  1.47 and 1.44 ms today, while the stand-in measures as it did (1.25–1.31 and 1.12 ms).
- **The levers,** if the rays' cost matters: trace at half resolution and let TAA fill in, or
  keep the 300 000 rocks out of the water's rays with an instance mask.

**The island's shadow on the water** (#105 step 4, 2026-09-30). The surface also asks for a
shadow ray per pixel, and `water/reflections` traces it beside the mirror ray. Three runs each,
alternating, the previous commit against this one:

| View | previous commit | with the shadow rays | water/reflections |
|---|---|---|---|
| coast, 1600 × 900 | 1.62 ms | 1.65 ms | 0.17 → 0.20 |
| from the sea, 1600 × 900 | 1.42 ms | 1.44 ms | 0.09 → 0.11 |
| north-west into a 10° sun | 1.45 ms | 1.52 ms | 0.07 → 0.14 |
| coast, 2560 × 1440 | 3.10 ms | 3.21 ms | 0.42 → 0.49 |

- **A shadow ray costs less than a mirror ray** (the first hit ends it, and no hit is shaded):
  0.03 ms of the frame at 900p, 0.07 at 1440p.
- **Into a low sun** they cost the most, 0.07 ms: the rays from the water in front of the
  island cross its slopes and rocks on their way to the sun, where elsewhere they leave the
  scene at once.

**The shore's damping** (#105 step 5, 2026-09-30). The surface reads the floor's depth per
vertex and fragment and damps each cascade by it: `water/surface` 0.074 → 0.082 ms at the
coast and 0.090 → 0.101 ms from the sea; the frame 1.64 → 1.66 and 1.45 → 1.46 ms (three runs
each, alternating).

**The shore's waves** (#105 step 5, 2026-09-30). Three trains per vertex and pixel near the
shore (a table read each, the coast distance's gradient, two value noises), the foam's pattern
where there is foam. Against step 4 (before the damping), three runs each, alternating:

| View | water/surface | frame |
|---|---|---|
| coast | 0.076 → 0.136 ms | 1.65 → 1.72 ms |
| from the sea (the whole coast's shallows) | 0.090 → 0.164 ms | 1.45 → 1.52 ms |
| the beach from 60 m up | 0.095 → 0.204 ms | 1.64 → 1.76 ms |

- **Where it goes:** the vertex shader's trains 0.03 ms and the fragment's 0.03 ms from the sea,
  measured by switching each off. The trains skip the water deeper than they reach (45 m for
  the 12 s train), which leaves the shallows all round the island in the sea view.
- **The levers:** an index buffer for the surface (it is drawn without one, so each vertex is
  shaded six times), and the trains starting nearer the shore.

**The wet sand** (#105 step 5, 2026-09-30). The layered ground reads the shore's field once a
pixel and, within the swash's reach above the sea, its run-up at 14 past instants (three trains
each). `shading/layered` +0.012 ms at the coast (0.382 → 0.396), nothing measurable from the sea,
+0.045 ms above the beach (0.465 → 0.510), where most pixels are within reach. Three runs each,
alternating, on a slightly slower GPU than the runs above.

**The rivers** (#105 step 6, 2026-10-01). 43 ribbons of 16 397 points, four quads across,
drawn in `water/surface` after the sea: 390 000 vertices, each reading the ground's heights
twice. Their mirror and shadow rays join the sea's in `water/reflections`. Three runs each,
alternating, against the wet sand's commit (the waves held at 12 s):

| View | frame | water/surface | water/reflections |
|---|---|---|---|
| coast (a river mouth far off) | 1.721 → 1.736 ms | 0.136 → 0.153 | 0.208 → 0.208 |
| the largest river's valley from 200 m | 1.809 → 1.840 ms | 0.142 → 0.162 | 0.120 → 0.121 |
| two streams on the plain from 40 m | 1.536 → 1.577 ms | 0.058 → 0.079 | 0.017 → 0.035 |
| a stream from 16 m | 1.457 → 1.541 ms | 0.056 → 0.082 | 0.017 → 0.050 |
| the island from 2.5 km up | 2.176 → 2.206 ms | 0.179 → 0.195 | 0.080 → 0.081 |

- **The vertices** cost about 0.017 ms wherever the camera is: every ribbon is drawn every
  frame, and the clipper throws away what is off screen. The lever: a draw per river, or per
  stretch of 64 points, culled by its bounds. (Done 2026-10-01: runs of 64 segments culled
  against the frustum on the CPU, neighbours merged into one draw: `water/surface` 0.080 →
  0.070 ms for the stream from 16 m, 0.099 → 0.090 down a river, 0.094 → 0.086 over a lake;
  unchanged where the whole island is in view; the images the same to the pixel.)
- **The rays** grow with the river's pixels, as the sea's do: 0.03 ms for the stream seen from
  16 m.

**The rivers' beds, mouths and stones** (#105, 2026-10-01). The channels carved on cells of a
metre (36 267 cells of 8 m refined, 2.9 M fine vertices in the island's mesh), a gravel layer
under the water, the ribbons level in the channels, the sea's shading mixing the rivers in at 25
mouths (a grid of 128 m cells lists the mouths reaching each), 2 525 stones as boulder instances
and in the ribbons' flow. Three runs each, alternating, against step 6's commit:

| View | frame | water/surface | water/reflections | shading/layered |
|---|---|---|---|---|
| coast | 1.662 → 1.695 ms | 0.148 → 0.154 | 0.196 → 0.200 | 0.342 → 0.343 |
| the valley from 200 m | 1.738 → 1.786 ms | 0.153 → 0.164 | 0.115 → 0.119 | 0.444 → 0.447 |
| the plain from 40 m | 1.495 → 1.530 ms | 0.073 → 0.076 | 0.033 → 0.034 | 0.380 → 0.397 |
| the stream from 16 m | 1.439 → 1.471 ms | 0.078 → 0.082 | 0.044 → 0.043 | 0.349 → 0.369 |
| the island from 2.5 km | 2.082 → 2.122 ms | 0.185 → 0.191 | 0.078 → 0.081 | 0.291 → 0.295 |
| down a river from 3 m | 1.476 → 1.565 ms | 0.089 → 0.092 | 0.137 → 0.120 | 0.288 → 0.377 |
| the mouth from 110 m | 1.720 → 1.777 ms | 0.157 → 0.166 | 0.113 → 0.123 | 0.538 → 0.556 |

- **The bed's layer** blends with the grass's, two textured materials a pixel: +0.09 ms of
  `shading/layered` where it fills the view.
- **The plume** loops over the mouths the pixel's cell lists: 0.006 ms over the coast's sea (a
  loop over all 25 mouths cost 0.04 ms).
- **The rest** is geometry: the refined cells, and the stones drawn and traced.

**The lakes** (#105 step 7, 2026-10-01). 15 planes at their levels, clipped to their masks and
drawn in `water/surface` between the sea and the rivers, shaded as the rivers' water; their
shores refined to a metre (51 958 refined cells in all). Three runs each, alternating, against
the rivers' commit:

| View | frame | water/surface | water/reflections | shading/layered |
|---|---|---|---|---|
| the west lake from 30 m | 1.559 → 1.611 ms | 0.071 → 0.088 | 0.033 → 0.067 | 0.362 → 0.377 |
| the east lake | 1.411 → 1.454 ms | 0.070 → 0.080 | 0.024 → 0.047 | 0.302 → 0.324 |
| the round lake | 1.490 → 1.577 ms | 0.071 → 0.094 | 0.024 → 0.075 | 0.320 → 0.375 |
| coast | 1.684 → 1.676 ms | 0.155 → 0.155 | 0.198 → 0.186 | 0.341 → 0.337 |
| the island from 2.5 km | 2.125 → 2.135 ms | 0.194 → 0.195 | 0.081 → 0.082 | 0.295 → 0.293 |

- **The rays** are most of a lake's cost: a mirror and a shadow ray per pixel of water.
- **The silt** under the shallows blends with the grass's layer: up to +0.055 ms of
  `shading/layered` where a shore fills the view.

**The coast's definition** (#106, 2026-10-01). The shore smoothed in the field, its contours'
cells refined (76 856 refined cells in all), and the island's layer lookup wandering by a texel.
Three runs each, alternating, against the lakes' commit: the first view 1.691 → 1.709 ms, along
the beach from 8 m 1.864 → 1.887 ms, over the south beach from 60 m 1.799 → 1.826 ms, the island
from 2.5 km 2.132 → 2.152 ms. The wandering lookup costs up to 0.02 ms of `shading/layered` (two
noise lookups a pixel of the island's ground); the rest is the refined cells.

**The sand's top by height** (#106, 2026-10-01): the layered pass draws the sand under 2.5 m from
the ground's height under each pixel (`RenderLayer::contour`). Three runs each, alternating,
against 3c651fd: `shading/layered` +0.010 to +0.023 ms over six views (the first view 0.356 →
0.374 ms, the island from 2.5 km 0.309 → 0.332). The noise runs only within the contour's wander
and band (the first version paid for it on every pixel, up to +0.033 ms).

**The sea's surface indexed** (#105, 2026-10-01): each clipmap level's lattice points are its
vertices, indexed by its quads, in blocks of 32 × 32 quads drawn only when their box can show
(the vertex shader ran 1.28 M times a frame, six a quad, the quads under the finer level
included). The same images to the bit. Three runs each, alternating, against 2ccd23c:

| View | frame | water/surface |
|---|---|---|
| coast (the first view) | 1.712 → 1.668 ms | 0.149 → 0.101 |
| the island from 2.5 km | 2.168 → 2.123 ms | 0.190 → 0.144 |
| along the beach from 8 m | 1.849 → 1.804 ms | 0.148 → 0.105 |
| the coast east from 70 m | 1.661 → 1.617 ms | 0.111 → 0.065 |
| over the south beach from 60 m | 1.768 → 1.724 ms | 0.191 → 0.145 |
| the round lake | 1.582 → 1.549 ms | 0.086 → 0.051 |

**The island's water at 2560 × 1440** (2026-10-01, after the rivers' beds, the lakes, the coast,
the ground's smoothing, the rivers' culling; `--water`, three runs each, the waves held at 12 s):

| View | frame | water/surface | water/reflections | shading/layered |
|---|---|---|---|---|
| coast (the first view) | 3.05 ms | 0.242 | 0.411 | 0.890 |
| the stream from 16 m | 2.64 ms | 0.089 | 0.090 | 0.909 |
| down a river from 3 m | 2.97 ms | 0.136 | 0.394 | 0.924 |
| the stone in the fastest water, at the largest mouth | 3.41 ms | 0.295 | 0.514 | 1.153 |
| a lake from 3 m over its water | 2.90 ms | 0.176 | 0.457 | 0.865 |
| the island from 2.5 km | 3.50 ms | 0.350 | 0.195 | 0.723 |

The water's rays are the larger share wherever water fills the view (a mirror and a shadow ray a
pixel); the surface pass stays under 0.35 ms.

The same views after the swash's line, the sand's contour, the indexed surface and the refracted
path (2d3973a; three runs each, the waves held at 12 s):

| View | frame | water/surface | water/reflections | shading/layered |
|---|---|---|---|---|
| coast (the first view) | 3.03 ms | 0.186 | 0.409 | 0.932 |
| the stream from 16 m | 2.61 ms | 0.054 | 0.089 | 0.926 |
| down a river from 3 m | 2.94 ms | 0.100 | 0.394 | 0.930 |
| the stone in the fastest water, at the largest mouth | 3.50 ms | 0.258 | 0.511 | 1.284 |
| a lake from 3 m over its water | 2.88 ms | 0.141 | 0.458 | 0.876 |
| the island from 2.5 km | 3.51 ms | 0.305 | 0.195 | 0.785 |

- The indexed surface takes 0.035 to 0.056 ms off `water/surface`.
- The sand's contour adds 0.011 to 0.131 ms to `shading/layered`: more at 1440p than the 1600 ×
  900 runs showed (0.010 to 0.023), and most where the beach fills the view (the stone's view at
  a mouth). Most of it is the contour's code in the pass, not its work: without the third
  layer's block the compiler drops much of the bookkeeping, and `shading/layered` falls by 0.03
  to 0.065 ms even in the island's view, where three layers meet in few pixels. Shading that
  third layer as a flat colour saved nothing. Restructuring the block (fewer live arrays) is the
  lever. (Not the arrays but the third layer itself: "The contour's third layer" below, #111.)

**The coastal plain's rivers** (#112, #113, #114, 2026-10-01): da572f7 (the plain) against
78f46a0 (the water seen up a steep valley from low, the beds per pixel, the banks by the bend,
the riparian strip); the waves held at 12 s, alternating runs.

| View | 1600 × 900, frame (3 runs) | `shading/layered` | 2560 × 1440, frame (2 runs) | `shading/layered` |
|---|---|---|---|---|
| coast (the first view) | 1.668 → 1.668 ms | 0.325 → 0.326 | 3.118 → 3.119 ms | 0.851 → 0.850 |
| the island from 2.5 km | 2.232 → 2.220 ms | 0.338 → 0.333 | | |
| a river on the plain from 40 m (`-929,45,-4399,83,-40`) | 1.753 → 1.764 ms | 0.620 → 0.625 | 3.557 → 3.580 ms | 1.629 → 1.649 |
| down a lowland river from 3 m (`-929,15.2,-4399,83,-10`) | 1.481 → 1.472 ms | 0.327 → 0.313 | | |
| up a steep river from 2 m (`-1112,80.1,-3083,-97,4`) | 2.007 → 1.963 ms | 0.658 → 0.582 | 4.091 → 3.906 ms | 1.683 → 1.423 |
| a lake entry from 50 m (`-1700,50,-3072,89.9,-62`) | 1.785 → 1.809 ms | 0.445 → 0.475 | 3.725 → 3.790 ms | 1.199 → 1.295 |

- Up the steep river the water now covers the valley's floor: less ground shaded, more water
  (`water/reflections` 0.207 → 0.230 ms, `water/surface` 0.064 → 0.067).
- Over the lake entry the riparian strip's edges add layer pairs: `shading/layered` +0.03 ms,
  +0.1 ms at 1440p (the third layer's cost, #111).
- **Stability** (pixels changing by more than two levels, still camera, TAA on): the same
  within 0.01 % on every view but up the steep river, 0.26 → 0.36 % from one frame to the next
  (the ripples of the water now drawn there); after 32 frames under 0.002 % everywhere.

**The rivers sized by D-041's regional curves, `k` = 3** (#112, 2026-10-01): the same build
with `--river-k 0` (the catchment's square root) against the default; the same views, three
runs each, alternating, 1600 × 900.

| View | frame | `water/reflections` | `water/surface` | `shading/layered` |
|---|---|---|---|---|
| coast (the first view) | 1.653 → 1.668 ms | 0.127 → 0.138 | 0.119 → 0.120 | 0.334 → 0.334 |
| the island from 2.5 km | 2.164 → 2.178 ms | 0.083 → 0.081 | 0.161 → 0.163 | 0.322 → 0.325 |
| a river on the plain from 40 m | 1.688 → 1.690 ms | 0.026 → 0.029 | 0.028 → 0.030 | 0.634 → 0.635 |
| down a lowland river from 3 m | 1.451 → 1.447 ms | 0.059 → 0.075 | 0.043 → 0.049 | 0.319 → 0.320 |
| up a steep river from 2 m | 1.879 → 1.973 ms | 0.216 → 0.284 | 0.061 → 0.072 | 0.550 → 0.540 |
| a lake entry from 50 m | 1.769 → 1.758 ms | 0.212 → 0.211 | 0.108 → 0.109 | 0.456 → 0.448 |

- The cost follows the water on screen: up the steep river the wider water fills more of the
  valley's floor.
- **Stability** (still camera, TAA on): the same on every view but up the steep river, 0.41 →
  0.66 % from one frame to the next (more rippling water); after 32 frames under 0.001 %.

**The rivers' valleys** (#116, 2026-10-01): the same build with `--no-valleys` against the
default; three rounds of every view without then with (a cook per switch), 1600 × 900.

| View | frame | `water/reflections` | `water/surface` | `shading/layered` |
|---|---|---|---|---|
| coast (the first view) | 1.668 → 1.657 ms | 0.138 → 0.131 | 0.118 → 0.120 | 0.334 → 0.333 |
| the island from 2.5 km | 2.176 → 2.174 ms | 0.082 → 0.084 | 0.162 → 0.160 | 0.326 → 0.326 |
| a river on the plain from 40 m | 1.694 → 1.693 ms | 0.029 → 0.030 | 0.030 → 0.031 | 0.635 → 0.633 |
| down a lowland river from 3 m | 1.468 → 1.438 ms | 0.077 → 0.061 | 0.049 → 0.044 | 0.324 → 0.319 |
| up a steep river from 2 m | 2.022 → 1.971 ms | 0.296 → 0.224 | 0.072 → 0.061 | 0.568 → 0.604 |
| a lake entry from 50 m | 1.803 → 1.790 ms | 0.224 → 0.215 | 0.110 → 0.109 | 0.469 → 0.469 |
| the logged slot from 3 m (`-3083,48.3,-376,123.7,-10`) | 1.916 → 1.959 ms | 0.252 → 0.262 | 0.060 → 0.060 | 0.538 → 0.570 |

- The views move with what is on screen: up the steep river, less water and more of its
  floor's ground; in the slot, the walls' foot.
- At start the carve takes 0.57 s, and the island's cook 30.3 → 30.9 s.

**The steep valleys' look** (#118, 2026-10-01): d6699a7 (the baseline worktree) against the
gravel, scree and scrub layers with the bank stones and the rubble; three runs each,
alternating, 1600 × 900.

| View | frame | `shading/layered` | `water/reflections` |
|---|---|---|---|
| coast (the first view) | 1.658 → 1.664 ms | 0.332 → 0.334 | 0.130 → 0.130 |
| the island from 2.5 km | 2.171 → 2.178 ms | 0.324 → 0.325 | 0.084 → 0.084 |
| a river on the plain from 40 m | 1.693 → 1.695 ms | 0.631 → 0.636 | 0.030 → 0.030 |
| up a steep river from 2 m | 1.960 → 2.057 ms | 0.599 → 0.681 | 0.223 → 0.228 |
| the logged slot from 3 m | 1.955 → 2.016 ms | 0.565 → 0.617 | 0.263 → 0.267 |
| the slot from 40 m (`-3083,88.3,-376,123.7,-45`) | 1.881 → 1.936 ms | 0.689 → 0.739 | 0.049 → 0.050 |
| the hills from 250 m (`-3083,250,-376,123.7,-25`) | 1.609 → 1.635 ms | 0.452 → 0.472 | 0.039 → 0.047 |

- The valleys' views pay in `shading/layered`: more of their pixels now shade two layers
  (gravel, scree, scrub and rock). A third layer comes only from the sand's contour (#111).
- At start the three texture sets take 210 ms and the painting 0.14 s.

**The steep rivers' steps and pools** (#122, 2026-10-01): the same build with `--no-steps`
against the default; two rounds of every view without then with (a cook per switch), 1 500
frames each, 2560 × 1440.

| View | frame | `water/surface` | `water/reflections` | `shading/layered` | `geometry/instance cull` |
|---|---|---|---|---|---|
| a stream near the head from low (`-939,325.0,-177,126.5,-6`) | 2.822 → 2.823 ms | 0.049 → 0.069 | 0.109 → 0.069 | 0.952 → 0.935 | 0.060 → 0.061 |
| up a steep river from 2 m | 4.946 → 4.196 ms | 0.240 → 0.185 | 1.278 → 0.954 | 1.809 → 1.174 | 0.044 → 0.045 |
| the island from 2.5 km | 3.497 → 3.588 ms | 0.343 → 0.373 | 0.188 → 0.189 | 0.704 → 0.703 | 0.103 → 0.113 |
| the island from 2.5 km, fewer stones | 3.620 → 3.675 ms | 0.361 → 0.389 | 0.194 → 0.194 | 0.734 → 0.737 | 0.113 → 0.115 |

- Those three rows had a row of boulders on every lip (25 740 stones); the last has one or
  two on three lips in five (5 640 stones, after the owner's look), timed later in the session
  (both columns a little slower than the rows above).
- Up the steep river a lip's boulders now stand in front of the camera and hide much of the
  water and the valley's floor: the view is not the same scene.
- The river points are 38 534 (17 652): from 2.5 km `water/surface` takes 0.03 ms more for the
  steps' segments. The stones' cull took 0.01 ms more with the rows, nothing measurable now.
- At start the steps take no measurable time; the island's tiles cook again when the flag
  changes (their key holds the rivers' parameters).

**Fewer, larger rivers** (#123, 2026-10-01): the same build with `--island-basins 0
--island-grade 0 --no-brooks` (the island before) against the default, a different island;
two rounds of each view without then with, 1 500 frames each, 2560 × 1440.

| View | frame | `water/surface` | `water/reflections` | `shading/layered` | software raster 1 |
|---|---|---|---|---|---|
| the island from 2.5 km (`-6500,2500,-1416,-90,-35`) | 3.539 → 3.555 ms | 0.368 → 0.356 | 0.186 → 0.187 | 0.705 → 0.698 | 0.748 → 0.788 |
| the plain from 200 m (`0,200,5400,0,-8`) | 2.581 → 2.627 ms | 0.153 → 0.155 | 0.124 → 0.120 | 0.699 → 0.693 | 0.129 → 0.214 |

- From 2.5 km the second round; in the first the GPU ran slower both ways (3.620 → 4.083 ms,
  every zone higher).
- Over the plain the software raster draws more of the new ground in view, the island's
  shape, not a cost of the rivers: 32 259 river points (38 534), 4 226 stones (5 640).
- At start the island's heightfield is generated once in 7.1 s, then read from the cache.

**Under the water** (#108, 2026-10-01): the previous commit against this one, two rounds of
each view, 1 500 frames each, 2560 × 1440. Within 20 m of the sea's level the frame finds the
water at the camera (`water/at-camera`), draws the sea with the shader that can see it from
below, and runs `water/under` indirectly: none of its groups while the near plane stands over
the water.

| View | frame | `water/surface` | `water/at-camera` | `water/under` |
|---|---|---|---|---|
| the island from 2.5 km (`-6500,2500,-1416,-90,-35`) | 3.508 → 3.505 ms | 0.355 → 0.353 | — | — |
| the plain from 200 m (`0,200,5400,0,-8`) | 2.629 → 2.608 ms | 0.158 → 0.156 | — | — |
| the largest mouth from 4 m (`4384,4.0,-2840,-88.9,-20`) | 3.239 → 3.263 ms | 0.434 → 0.455 | 0.008 | 0.005 |
| 3 m under the sea, across the floor (`4770,-3.0,-2847,91.1,-10`) | 3.152 ms | 0.442 | 0.018 | 0.095 |

- Over the water within reach, the surface's shader holds the view from below beside the one
  from above: 0.02 ms more at the mouth.
- Under the water, the surface shades from above first in every pixel (a quad's derivatives),
  then from below, and asks for no rays (`water/reflections` 0.04 ms there).
- `water/at-camera` is one group of four threads, the waves stepped back four times to the
  point they carry over the camera, then a corner of the mesh's quad each.

**The caustics** (#108, 2026-10-02): `--no-caustics` against the default, the same build, two
rounds of each view, 1 500 frames each, 2560 × 1440. The floor under the sea samples the slopes
of two cascades four times each, in the layered pass.

| View | `shading/layered` | frame |
|---|---|---|
| coast (the first view, 25 m up) | 1.084 → 1.146 | 3.419 → 3.485 ms |
| the island from 2.5 km | 0.639 → 0.632 | unchanged |
| 3 m under the sea, across the floor | 0.818 → 0.903 | 2.970 → 2.969 ms |
| 6 m under, the floor filling the view | 1.019 → 1.136 | 2.911 → 3.049 ms |

- From 2.5 km the floor's pixels span metres, where the caustics fade out and are skipped.
- `FORGE_SHADER_STATS=resolve_layered`: 96 registers before and after, the binary 2 KB
  larger.
- These rounds ran about 0.25 ms faster in every view than those of the table above (the GPU's
  clocks); compare within a table.

**Under the lakes and the rivers** (#108, 2026-10-02), two rounds, 2560 × 1440:
- 9 m under the largest lake looking up (`2248,20.2,-1184,0,25`): 1.99 ms, `water/under`
  0.080, `water/at-camera` 0.007.
- 1.5 m under it looking across (`2248,27.5,-1184,0,0`): 2.43 ms, `water/under` 0.082.
- In the largest river by its mouth (`4384,-0.2,-2840,-88.9,5`): 2.08 ms, `water/under` 0.084.
- Over the water the rivers and the lakes keep the shader seen from above alone, unless the
  camera stands in or over one of them or within 2 m of the sea: the views of the table above
  are unchanged.

**Moving geometry** (#79, 2026-10-02): `--movers` 0, 1 000 and 10 000 barrels on the rivers, the
same build, two rounds, 1 500 frames each, 2560 × 1440.

| View | frame: 0 → 1 000 → 10 000 | `movers/motion` | `movers/upload` | `geometry/instance cull` |
|---|---|---|---|---|
| the first barrel from 4 m (`-238.2,318.14,-1843.9,135.2,-18.1`) | 3.62 → 3.64 → 3.71 ms | 0.032 | 0.002 → 0.006 | 0.048 → 0.055 → 0.059 |
| the largest mouth from 4 m (`4384,4.0,-2840,-88.9,-20`) | 3.05 → 3.15 → 3.13 ms | 0.032 | 0.002 → 0.006 | 0.031 → 0.036 → 0.039 |

- `movers/cell bounds` 0.003 ms whatever the count; `movers/motion` is a pass over the screen,
  its cost the pixels', not the movers'.
- The rounds' frame times vary by up to 0.09 ms with 10 000 movers (3.759 and 3.666 ms).

**The probes and the movers** (#299, 2026-10-18): the village's main street at 15:00
(`--view=-79.8,1.7,-272.0,-98.3,0`), 240 frames, best of three, with `--people 15` (21–28
walkers, movers) and without.

| | without walkers | with walkers | `gi/probe rays` with walkers |
|---|---|---|---|
| before (the probes read the movers) | 6.53 ms | 7.18 ms | 5.08 ms |
| serial frame (`FORGE_ASYNC=0`), before | 6.60 ms | 6.59 ms | |
| the probes' ray query of the movers skipped alone | | 7.16 ms | 5.08 ms |
| after (`ProbeParams::movers` off) | 6.50 ms | 6.52 ms | 3.29 ms |

The cost was the probes' wait for the movers' upload on the other queue, not their rays.

**The probes and the leaf cards** (#297, 2026-10-19): the village at 15:00, 240 frames, best of
three. The probes' rays met every leaf card of a crown as a candidate; they now meet each plant's
opaque crown proxy (D-036, `--leaf-probes` the A/B).

| View | cards: frame, `gi/probe rays` | crown proxies | no plants in the probes |
|---|---|---|---|
| the main street (`-79.8,1.7,-272.0,-98.3,0`) | 6.16, 3.02 ms | 4.63–4.66, 1.48–1.49 ms | 3.75, 0.79 ms |
| the green (`12.9,1.7,-226.0,176.1,-5`) | 5.43, 2.43 ms | 4.24, 1.22 ms | 3.57, 0.70 ms |
| the garden (`-50.7,1.7,-116.7,163.7,0`) | 4.34, 1.54 ms | 3.62, 0.82 ms | 3.34, 0.59 ms |
| the air view | 4.41, 1.45 ms | 4.39, 1.32 ms | 4.28, 1.28 ms |

**The trees' ladder** (D-075 step 2, #302, 2026-10-19; city-plan's `--tree-ladder`, on by default since 2026-10-25): the plants
cross from their cards to their crowns' shells once the shells' lumps stand 6 pixels across,
dithered over a quarter of that size either side. The village at 1600 × 900, DLAA, one run each
(the air view's three runs: still, at its start and gliding at 12 m/s):

| View | frame | `meshlet pass 1` | `cluster cull 1` | `software raster 1` |
|---|---|---|---|---|
| the air view | 4.69 → 4.34–4.38 ms | 1.30 → 1.10 | 0.51 → 0.34 | 0.17 → 0.20 |
| the air view, gliding | 4.59 → 4.32 ms | 1.25 → 1.06 | 0.45 → 0.27 | 0.14 → 0.19 |
| the main street | 4.81 → 4.72 ms | 0.51 → 0.59 | 0.33 → 0.27 | 0.06 → 0.00 |
| the green | 4.43 → 4.46 ms | 0.42 → 0.51 | 0.35 → 0.30 | 0 |

From the air most trees have crossed: their shells are fewer clusters than their cards. On the
ground more of the visible trees are in the band, where both meshes take the cut-outs' raster
(`meshlet pass 1` +0.08 ms). The instance culls are unchanged (0.03 ms). To time on the serial
frame (`FORGE_ASYNC=0`) before the ladder becomes the default.

**The far shadows** (D-075 step 3, the same day; with the ladder, `--far-shadows 0` the A/B): the
shadow rays from points 60 m off and more meet each plant's opaque proxy, not its cards. Two runs
each:

| View | frame | `shadow/trace` |
|---|---|---|
| the air view | 4.17–4.24 → 4.04–4.09 ms | 0.22 → 0.11 |
| the main street | 4.58–4.67 → 4.60–4.71 ms (noise) | 0.35 → 0.35 |
| the green | 4.31 → 4.33–4.38 ms (noise) | 0.137 → 0.132 |

Every shadow ray through a crown from the air tested its cards against the leaf atlas; the
proxy is opaque, so the hardware ends them. The main street's shadows fall within 60 m.

**The trees' impostors** (D-075 step 4, #302, 2026-10-22; city-plan's `--tree-ladder
--impostors`, 40 px): the village at 1600 × 900, DLAA, best of three runs, the ladder alone
against the ladder with the impostors:

| View | The frame | `impostors/draw` | `geometry/meshlet pass 1` |
|---|---|---|---|
| The air view | 4.03 → 3.92 ms | 0.21 | 0.99 → 0.93 |
| The main street | 5.11 → 5.12 ms | 0.06 | 0.66 → 0.68 |

From the air the far woods' shells give way to quads; on the street few plants are small enough.
The quad stands at the front of the plant's sphere and the pass writes no depth nearer than it
(`SV_DepthLessEqual`), so the depth test rejects the hidden far trees' pixels before they are
shaded: on the street the pass went 0.14 → 0.06 ms (a centred quad writing its depth turned the
early test off). With nothing crossed it costs 0.03 ms. Block-compressed (BC7 and BC5, D-047),
the atlases cost the pass less to read: 0.21 → 0.19 ms from the air, 0.07 → 0.05 on the main
street, the frames unchanged. The bake (`impostor/downsample`, `impostor/mips`,
`impostor/occlusion` until 2026-10-25, `impostor/compress`, `impostor/upload`,
`impostor/read back`: the village's 27 kinds in 1.4 s) runs before the first counted frame,
outside the run's profile; found in the derived cache, the 27 kinds' blocks are copied in
(`impostor/upload`) in 0.33 s. With the clouds' shadow map read and the movers' structure on the
shadow ray (2026-10-25), the pass stays at 0.19 ms from the air. With the probes' light looked up
once a tree in its vertex shader and the leaves' baked Fresnel weight (2026-10-25, D-075's "far
woods' colour"), it costs 0.03–0.05 ms more: the owner's flight-in, riverbank and meadow views
0.239 → 0.287, 0.269 → 0.301 and 0.259 → 0.299 ms (their frames 3.91 → 3.83, 4.37 → 4.27 and
4.12 → 4.01 ms, run to run). The same lookups for each pixel cost the pass 0.17 ms.

**The plants' crowns kept whole** (D-075, 2026-10-25, `flora::CROWN_SECTIONS`): the cluster LOD
no longer shrinks the crowns' cores, so a far crown draws every core and card until its ladder
crosses. The village at 1600 × 900, DLAA, one run each:

| View | Without the ladder | `--tree-ladder --impostors` |
|---|---|---|
| The default air view | 5.37 → 6.25 ms | 4.56 → 4.78 ms |
| The owner's meadow view (`0,105.08,228.99,0,-24.1`) | 5.28 → 6.09 ms | 4.52 → 5.03 ms |
| The owner's waterfront view (`-4.67,89.49,194.07,0,-24.1`) | 5.28 → 6.08 ms | 4.57 → 4.83 ms |
| The map check's air / house / main / garden | 4.65 → 5.54, 5.93 → 6.12, 5.35 → 5.61, 4.70 → 4.82 ms | |

Without the ladder the far woods' cores are all drawn; with it the shells and the impostors take
most of them, the cost the ladder was built to save.

**The impostors' fade beside the ladder's crossing** (D-075, #363, 2026-10-29): the village at
1600 × 900, DLAA, noon, still, 900 fixed steps; two rounds of the base and the fix, interleaved,
three runs each, the mean frame:

| View | The frame | `geometry/meshlet pass 1` | `impostors/draw` |
|---|---|---|---|
| The default air view | 3.83 → 3.85 ms | 0.91 → 0.94 | 0.26 → 0.28 |
| The main street (`-79.8,1.7,-272.0,-98.3,0`) | 4.92 → 4.98 ms | 0.76 → 0.78 | 0.15 → 0.17 |

The cut-outs' raster reads the fade's share from the instance's ladder value: measured per pixel
instead, the air view's pass 1 cost 0.11 ms more. Run apart (an hour between), the same frames
read 3.85 → 4.0 ms: compare interleaved. The alternative, each fade moved below the end of its
crossing, drew the shells farther: pass 1 0.91 → 1.15 ms from the air.

**Grass near the camera** (#300, D-075, 2026-10-22; city-blocks' `--grass`, 50 m, first
20 m): the village at 1600 × 900, DLAA, the green's view (`12.9,1.7,-226.0,176.1,-5`)
over the park's grass, its map 1.44 M cells and 3.95 M blades (5.58 M since the densities rose
to 56 and 80 a cell).

| | `grass/count` | `grass/scan` | `grass/emit` | `grass/raster` | The frame |
|---|---|---|---|---|---|
| The green, still | 0.021 ms | 0.008 | 0.002 | 0.091 | 4.70 ms |
| A metre lower, eyes at 0.6 m | 0.021 | 0.008 | 0.002 | 0.102 | 4.64 |
| Turning 4°/s | 0.019 | 0.008 | 0.002 | 0.099 | 4.54 (4.40 without) |
| The green, still, 50 m | 0.022 | 0.001 | 0.018 | 0.287 | 4.61 |
| A metre lower, 50 m | 0.021 | 0.001 | 0.018 | 0.293 | 4.48 |
| Turning 4°/s, 50 m | 0.024 | 0.001 | 0.019 | 0.282 | 4.79 |
| The green, still, 50 m, 56 and 80 a cell | 0.024 | 0.001 | 0.017 | 0.360 | 4.90 |
| A metre lower, 50 m, 56 and 80 a cell | 0.023 | 0.001 | 0.017 | 0.378 | 4.81 |
| Turning 4°/s, 50 m, 56 and 80 a cell | 0.023 | 0.001 | 0.018 | 0.351 | 4.89 |

The first three rows are the first reach, 20 m, whose end the owner saw as a curve. Thinning the
blades past 12 m with the rest widened took the 50 m raster to 0.18 ms, but D-075 keeps the
counts while Pixar's US 7,973,789 B2 runs: every blade stands to the reach.

With the wind (`--grass-wind`, 0.15 by default), "grass/motion" adds 0.015 ms: the blades' pixels
move with them, so a still view's swaying grass under DLAA stays as close to a supersampled run as
still grass (ꟻLIP 0.0465 against 0.0474 on the grass).

The blades' shading rides in `shading/standard`. **In motion,** turning 4°/s against a 2 × 2
supersampled run (`imgdiff --then`, the grass's crop): the pixels whose change differs by more
than 10 levels, 17.1 % with the blades' own normals and contrast, 7.1 % once they converge to
their clump's with distance, 6.3 % once their brightness meets the ground's at the reach (3.9 %
swaying in the wind, against a swaying reference; the bare lawn: 0 %); at the default 2 levels, 66 % and 59.5 % (the
bare lawn 6.5 %). Neither the coverage dither (no dither: 66 %) nor a 12 m reach (57 %) is the
cause: the stripes of lit blades over their dark gaps are. With the camera still, nothing moves.

The 50 m reach (first tried thinned) first converged the normals and contrast by the reach's
distance: the turn's flicker rose to 8.1 % (3.6 % at 20 m, over three pairs of frames; the lawn's
edge by ninths took the 20 m from 4.0 to 3.6 %). Converged by 20 m whatever the reach, it is
3.6 % at 20 and 50 m, every blade standing, and 0.1 % over the band from 17 m to the lawn's far
end. Converging by a blade's size on screen instead was unfair to the measure: the supersampled
reference's blades are smaller on its pixels, so it shaded them otherwise.

**Opacity micromaps for the cut-outs** (#333, 2026-10-23, D-075's last step): the leaf cards'
not-opaque triangles carry `VK_EXT_opacity_micromap` maps, so a ray passes their clear parts and
stops on their solid ones without the query loop (`forge_render::opacity`). On by default in
city-plan; `FORGE_OMM=0` builds without. The village at 600 m, 18:00, serial frame
(`FORGE_ASYNC=0`), mean of two or three runs each way:

| View | frame | `shadow/trace` | `gi/probe rays` |
|---|---|---|---|
| the forest (`--view=230,1.7,-200,90,0`) | 5.79 → 5.66 ms | 0.686 → 0.585 | 0.960 → 0.958 |
| the main street | 5.23 → 5.10 ms | 0.489 → 0.385 | 0.766 → 0.771 |
| the house | 5.15 → 5.07 ms | 0.193 → 0.174 | 0.895 → 0.895 |
| the green | 4.93 → 4.86 ms | 0.249 → 0.202 | 0.692 → 0.698 |
| the garden | 4.63 → 4.58 ms | 0.152 → 0.132 | 0.863 → 0.864 |

- **What is left of the cut-outs' cost:** with every ray forced opaque, the forest's
  `shadow/trace` is 0.353 ms. That ray stops on a card's first hit, holes and all, so it is a floor
  no correct shadow reaches. The maps leave 7 % of the cards' area unknown, the texels on a leaf's
  edge, and the rays still cross the crowns through their holes.
- **The probes' rays gain nothing:** the trees' cards are hidden from them (#297's proxies).
- **The bake at load:** 205,204 cut-out triangles over 8 distinct maps (the cards are the leaf
  atlas's four quarters), level 9, 512 KiB of micromap, in 113 ms. Sponza's plants (`--lab
  models --model Sponza`, with `FORGE_OMM=1`): 34,940 triangles, 8,102 maps at level 6, 7.5 MB,
  in 0.93 s.
- **One card's map for every cluster that draws it** (2026-12-12, #379, D-075). The bake had
  grown since: each cluster keeps its UVs in 16 bits of its own range, the baker told triangles
  apart by their UVs' bits, and on 2026-12-12 it classified 1,262 triangles for the village's
  lumps (82 maps, level 8 under the 32 MB budget, 1.3 s) and 127,000 with the leaves as
  shoots (`--twig-leaves`: level 4, 27 % of the micro-triangles unknown, 10–16 s). With each
  triangle's corners rounded to a sixteenth of a texel: 54 classified for the lumps (32 maps,
  level 9, 2 MB, 0.2–0.3 s) and 1,756 for the shoots (1,007 maps, level 8, 16 MB, 6 % unknown,
  1.4–2.3 s; a start 13–19 s → 5–6 s). RTX 5060 Laptop, 2000 × 1125, DLAA, 18:00, two alternating
  runs each (ms), the same images (D-075):

  | `--twig-leaves` | `shadow/trace` | `gi/probe rays` | `shading/standard` |
  |---|---|---|---|
  | the wood's edge (`--view=-40,1.7,178,139.1,12`) | 4.28, 4.06 → 3.48, 3.46 | 18.6, 17.9 → 17.0, 17.3 | 11.29, 11.23 → 10.95, 10.95 |
  | the main street | 3.44, 3.26 → 2.90, 2.90 | 13.4, 15.7 → 14.6, 14.3 | 9.30, 9.06 → 8.78, 8.96 |

  The lumps' passes are as they were (`shadow/trace` 2.20, 2.20 → 2.29, 2.22 and 2.07, 2.03 →
  2.03, 2.06): their maps were at level 8, and a level more leaves the same 7 % unknown.

**A cut-out row's triangles alone in the query loop** (#307, 2026-10-19): each mesh's structure
holds its opaque sections and its cut-out ones as two geometries (D-029). The village, best of
three, against the build before:

| View | frame | `gi/probe rays` | `shadow/trace` | `shadow/lamp rays` |
|---|---|---|---|---|
| the main street, 15:00 | 4.63 → 4.57 ms | 1.49 → 1.38 | 0.340 → 0.344 | |
| the green | 4.24 → 4.19 ms | 1.22 → 1.15 | 0.131 → 0.136 | |
| the garden | 3.63 → 3.61 ms | 0.81 → 0.78 | 0.100 → 0.103 | |
| the junction, 21:00 | 4.93 → 4.91 ms | 1.24 → 1.18 | 0.218 → 0.222 | 0.308 → 0.320 |
| the main street, 21:00 | 5.29 → 5.25 ms | 1.52 → 1.45 | 0.182 → 0.186 | 0.573 → 0.583 |

With the movers' acceleration structure (the second step), the same views and rounds:

| View | frame: 0 → 1 000 → 10 000 | `movers/tlas` | `water/reflections` | `gi/probe rays` | `shading/layered` |
|---|---|---|---|---|---|
| the first barrel from 4 m | 3.61 → 3.92 → 4.00 ms | 0.139 → 0.178 | 0.581 → 0.683 → 0.682 | 0.532 → 0.596 → 0.556 | 1.096 → 1.168 → 1.151 |
| the largest mouth from 4 m | 3.06 → 3.35 → 3.41 ms | 0.140 → 0.179 | 0.343 → 0.454 → 0.481 | 0.406 → 0.519 → 0.472 | 1.009 → 1.069 → 1.051 |

- About 0.3 ms with 1 000 movers: the build, 0.14 ms, then a second traversal for every ray,
  which the research put at 10–30 % of the ray passes (the reflections +17–32 %, the probes'
  rays +13–28 %, the shading's shadow rays +6 %).
- Going from 1 000 movers to 10 000 adds little: the traversal is the cost, not the movers.
- The build on the async compute queue gained nothing (3.89–3.98 ms against 3.91–3.93), as
  for the probes on this GPU (#95); it stays on the graphics queue.
- The probes' wake (#69, the third step), `gi/probe wake` on the compute queue: 0.010 ms with
  1 000 movers and 0.008 with 10 000 (600 frames from the largest mouth).

**The walker** (#196, 2026-10-08, `docs/demos/island.md`, "A walker on the island"). Its tick is
0.014 ms (0.027 at most): one `CharacterVirtual` on four height fields. Its first two tiles are
cut in 0.57 ms together. Its capsule and visor are the island's movers even while parked,
so the movers' passes run every frame:
- `movers/tlas` 0.029 ms;
- `movers/motion` 0.023 ms;
- `movers/cell bounds`, `upload` and `tlas instances` 0.008 ms.

`tools/timings.sh`, `FORGE_SETS=island`, against 4103a5f: 2.28–2.36 ms against 2.26–2.30.

**Movers that stand still** (#198, 2026-10-09). When no mover's record changed since the last
frame and no skinned mesh was bent, the movers' cell bounds, structure and motion are skipped:
the table, the cells and the structure hold them already, and their pixels keep the camera's
motion (`MeshletScene::set_movers_still` compares the records; the structure is imported as
built for the passes tracing rays).
- **The upload stays,** a microsecond's copy. The probes on the compute queue read the table, so
  they wait for it. With it skipped too, they started at once and ran into the culls: the
  movers' zones went to 0, but the island's frame grew 0.07 ms (the serial frame,
  `FORGE_ASYNC=0`, shrank 0.04–0.05 ms as it should).
- **Against `c775ba4`,** three runs each, alternating: the island 2.00–2.08 → 1.97–2.00 ms, its
  tour 1.86–1.89 → 1.85–1.86 ms. `movers/tlas` 0.034–0.038 → 0, `movers/motion` 0.017–0.019 →
  0, `movers/cell bounds` and `tlas instances` 0.006 → 0.
- **The lab's sleeping bodies** take it too. Their pixels' motion is the camera's from their
  depth, where the movers' pass rounded it through their frame: 1–176 px of the dominoes, the
  bridge, the tug and the tank's bench differ by at most 12 codes (ꟻLIP means under 0.0003).

**The sand round the walker** (#197, 2026-10-08, `docs/demos/island.md`, "The sand round the
walker"): a window of 601 × 601 points, 720 000 triangles. Measured over the walk of 1 800 frames
at a fixed step, against `--no-sand-window`:
- `geometry/meshlet pass 1` 0.133–0.145 ms against 0.062 (the window, and the tiles' clusters in
  it through the cut-outs' raster);
- `movers/motion` 0.024 against 0.020 (its mover marked still: 0.054 before);
- `skin/blas` 0.022 and `skin/vertices` 0.005 a frame on average. The skin pass and its refit now
  run only on frames that bring joints or heights.

About 0.10 ms a frame in all. On the CPU, a step every 2 m costs 3.4–3.9 ms, and a field built on
each change 1.0–1.5 ms, twice.

**Where the areas meet** (#199, 2026-10-08, `docs/demos/island.md`): the contour's continuous
share, its edge's breakup and the wander's second octave. `shading/layered` 0.318 → 0.319 ms on
the island's view, 0.340 → 0.343 ms on its tour (`tools/timings.sh`, three runs each,
alternating, against `ecd826f`): within the noise. The salt water's sand costs the start 283 ms
(seed 7, 16.7 M texels).

**The barrels afloat** (#177, 2026-10-08): the movers are now Jolt bodies on the island's
water, ticked on the CPU at 60 Hz (`docs/demos/island.md`, "Barrels afloat"). The GPU passes
above draw them as before (not measured again); this is the tick, with the fixed step:

| Barrels | Mean a tick | p99 |
|---|---|---|
| 41 | 0.17 ms | 0.26 ms |
| 101 | 0.23 ms | 0.37 ms |
| 1 001 | 1.10 ms | 1.49 ms |
| 10 001 | 13.6 ms | 28.9 ms |

With 10 000 the frame waits on the CPU (13–14 ms), so the GPU rows' 10 000 above are the
scripted barrels'. The ground's 71 height-field tiles are made in 54 ms at the start.

**A refit of the movers' structure against its rebuild** (#79's measure, 2026-10-02;
`FORGE_TLAS_REFIT=1`: built once with `ALLOW_UPDATE`, then updated in place). The same views,
two rounds of 1 500 frames, 2560 × 1440:

| View, movers | frame: rebuild → refit | `movers/tlas` | `water/reflections` | `gi/probe rays` |
|---|---|---|---|---|
| barrel, 1 000 | 4.07–4.15 → 4.01–4.07 ms | 0.146 → 0.019 | 0.69 → 0.69 | 0.64–0.67 → 0.50–0.51 |
| barrel, 10 000 | 4.18–4.28 → 4.13–4.21 ms | 0.199 → 0.028–0.030 | 0.71–0.72 → 0.76–0.77 | 0.65–0.67 → 0.54–0.55 |
| mouth, 1 000 | 3.54–3.60 → 3.50 ms | 0.146 → 0.019 | 0.47 → 0.47 | 0.47 → 0.35 |
| mouth, 10 000 | 3.66–3.69 → 3.64–3.73 ms | 0.198 → 0.030–0.033 | 0.49 → 0.52 | 0.50 → 0.39–0.40 |

- The update costs a seventh of the build.
- The tree it keeps updating degrades as the movers travel. With 10 000 the reflections cost
  0.03–0.05 ms more after 25 s, and would cost more the longer the run.
- The probes' rays on the compute queue take 0.1 ms less, likely because they trace the
  movers' structure and wait less for an update than for a build.
- The frame gains 0.03–0.10 ms with 1 000 movers and nothing beyond the rounds' spread with
  10 000. So the rebuild stays, as the research and the vendors advise for a TLAS. A refit with
  a rebuild every few hundred frames is the option if the frame ever needs that 0.1 ms.

**Built to trace fast** (`FORGE_TLAS_FAST_TRACE=1`: `PREFER_FAST_TRACE` instead of
`PREFER_FAST_BUILD`, which NVIDIA's 2022 best-practice post advises for a TLAS rebuilt every
frame, `docs/research/dynamic-scenes.md`). The same views and rounds:
- `movers/tlas` is the same: 0.144–0.146 against 0.147–0.150 ms with 1 000 movers, and
  0.203–0.207 against 0.196–0.200 with 10 000.
- The reflections and the probes' rays stay within the rounds' spread.
- The frame gains nothing: from the barrel with 10 000 it is slower (4.10–4.16 → 4.19–4.23 ms),
  from the mouth the same (3.67–3.73 → 3.66).
- With 10 000 instances or fewer the choice does not show in the traces on this GPU: the fast
  build stays, the flag remains for the A/B.

**Ships in the ballad** (#79's demo, `asteroids --ships N`; `docs/demos/asteroids.md`), the
ballad's flight, two rounds:

| Ships | frame | `movers/tlas` | `movers/motion` |
|---|---|---|---|
| 0 | 2.456–2.463 ms | — | — |
| 24 | 2.564–2.567 ms | 0.053–0.054 | 0.040 |
| 1 000 | 2.318–2.329 ms | 0.118 | 0.087–0.088 |

With 1 000 the ships crowd the corridor and hide rocks, so the frame is cheaper than without.

**Objects in the rivers** (#107, 2026-10-02): the water parting around the floaters, 1 000
barrels with and without `--no-floaters`, two rounds, 1 500 frames each, 2560 × 1440.

| View | `water/surface`: without → with the floaters | frame |
|---|---|---|
| the moored barrel from above (`-1954.0,51.69,249.9,77.1,-49.6`) | 0.069 → 0.081 ms | 3.38 → 3.39 ms |
| the largest mouth from 4 m (`4384,4.0,-2840,-88.9,-20`) | 0.451 → 0.446–0.479 ms | 3.47 → 3.42–3.51 ms |

- A pixel looks at the floaters its cell of a 16 m grid lists. Looping over all 64 in every
  river pixel cost 0.10 ms from the moored barrel and 0.34 ms from the mouth.

**Wakes in still water** (#107's second part, 2026-10-02): wave particles on the compute
queue, 1 000 barrels with and without `--no-wakes`, two rounds, 1 500 frames each, 2560 × 1440.

| View | frame: without → with | `wakes/advance` | `wakes/emit` | `wakes/slopes` | `water/surface` |
|---|---|---|---|---|---|
| the towed barrel (`2168.0,36.90,-1234.0,-102.9,-36.2`) | 3.60–3.62 → 3.68–3.70 ms | 0.101–0.105 | 0.014–0.017 | 0.010–0.011 | 0.267–0.269 → 0.277–0.278 |
| the first barrel (`-237.2,318.39,-1842.9,132.1,-21.2`) | 4.09–4.10 → 4.17–4.18 ms | 0.080–0.083 | 0.018 | 0.010 | 0.361–0.363 → 0.373–0.381 |

- `wakes/clear` 0.004 ms. The compute passes take 0.13 ms and the frame 0.08 ms more: the
  async queue hides some of it.

**Splashes** (#107's third part, 2026-10-02): ballistic spray, emitted and moved on the compute
queue and drawn after the water. 1 000 barrels with and without `--no-splashes`, two rounds,
1 500 frames each, 2560 × 1440.

| View | `splashes/draw` | `splashes/emit` | `splashes/advance` | drops alive at most |
|---|---|---|---|---|
| the dropped barrel, over its 10 s cycle (`2160.0,30.55,-1234.0,0.0,-8.5`) | 0.010 ms | 0.001 | 0.003 | 1 447 |
| the highest step from 8 m (`283.9,31.1,3133.0,-29.3,-8`) | 0.032 ms | 0.004 | 0.003 | 4 830 |

- **The frame's total moves through the async overlap, not the splashes' work.** It reads
  3.47–3.48 → 3.31 ms from the barrel and 3.66 → 3.64 from the step. With the splashes' compute
  passes first on the compute queue, the probes' rays overlap other graphics passes
  (`gi/probe rays` 0.60 → 0.42 ms, `shading/layered` 1.08 → 0.96, `temporal/TAA resolve`
  0.15 → 0.24).
- **Serially** (`FORGE_ASYNC=0`) the frame stays within the runs' spread, and the TAA resolve
  does not change with the reactive mask (0.146–0.171 ms either way).

**The bars in the large mouths** (#127, 2026-10-02): `--no-bars` against the default, the same
build, two rounds of each view without then with (a cook per switch), 1 500 frames each,
2560 × 1440.

| View | frame | `shading/layered` | `water/surface` | `water/reflections` |
|---|---|---|---|---|
| the largest mouth from 40 m back, 15 m up (`4249,15.1,-2810,-75.3,-20`) | 3.082–3.091 → 3.154–3.155 ms | 1.051–1.061 → 1.063–1.064 | 0.364–0.376 → 0.410–0.415 | 0.289–0.292 → 0.307–0.310 |
| the same from straight over its bars (`4335,119.1,-2832,0,-89`) | 2.865–2.871 → 2.901–2.902 ms | 1.151–1.153 → 1.155–1.158 | 0.176–0.177 → 0.186–0.192 | 0.168–0.171 → 0.191 |

- The water widened round the bars covers more of the view: `water/surface` takes 0.01–0.05 ms
  more and `water/reflections` 0.02, the frame 0.03–0.07 ms.
- The bars' 160 more 2 m cells draw no measurable time. `tools/timings.sh` is within noise on
  every view.

**The rivers' deltas into the lakes** (#120, 2026-10-02): `--no-deltas` against the default, the
same build, two rounds of each view without then with (a cook per switch), 1 500 frames each,
2560 × 1440.

| View | frame | `shading/layered` | `water/reflections` | `water/surface` |
|---|---|---|---|---|
| the trunk's delta from 40 m up (`1470,69,-1300,-107.2,-35`) | 3.612–3.622 → 3.629–3.661 ms | 1.345 → 1.372 | 0.234–0.270 → 0.358–0.361 | 0.129 → 0.135 |
| a brook into its bay from low (`2303,41.1,-890,-47.0,-20`) | 2.765–2.769 → 2.755–2.760 ms | 0.880 → 0.880 | 0.101 → 0.106 | 0.088 → 0.095 |

- Over the trunk's delta `water/reflections` takes 0.1 ms more, its water in view wider and
  shallower; the frame takes 0.01–0.05 ms more.
- The fans' 816 more refined cells of 2 m draw no measurable time. `tools/timings.sh` is within
  noise on every view (the island 1.601–1.607 ms against 1.604–1.606).

**The contour's third layer** (#111, 2026-10-01). `FORGE_SHADER_STATS=resolve_layered`
(`docs/PROCESS.md`) gives the layered pass's registers:
- With the sand's contour: 127 registers, no spill.
- Without the contour: 96, with about 19 a thread spilled to shared memory (4 864 bytes a
  group).
- The third layer the contour splits off decides between the two. With it shaded, even as a
  flat colour, the driver takes 127–128 registers and no spill, so an SM holds 16 of the pass's
  warps instead of 21.
- Moving no other part of the code changed that: the noise, the sort, packing the layers' ids,
  the scalars kept after the textures, `[branch]`, or a loop over the layers (128 even without
  the contour).

The pass now shades two layers at most. The lightest of three fades out, its weight taken off
the other two, so the blend stays continuous; and pairs with none of the contour's layers
(the sea floor, the rock) skip its block. Two rounds each (2560 × 1440) and three (1600 ×
900), alternating the committed shader, this one and the one without the contour block:

| View | `shading/layered` 1440p: before → now (none) | 900p: before → now (none) | frame 1440p: before → now |
|---|---|---|---|
| coast (the first view) | 0.884 → 0.845 (0.847) | 0.337 → 0.323 (0.320) | 3.14 → 3.11 ms |
| the stream from 16 m | 0.937 → 0.927 (0.923) | 0.356 → 0.349 (0.346) | 2.93 → 2.90 ms |
| down a river from 3 m | 0.908 → 0.898 (0.899) | 0.348 → 0.341 (0.338) | 2.83 → 2.82 ms |
| the stone at the largest mouth | 1.199 → 1.141 (1.180) | 0.448 → 0.427 (0.445) | 2.97 → 2.92 ms |
| a lake from 3 m over its water | 0.841 → 0.832 (0.823) | 0.322 → 0.320 (0.318) | 2.73 → 2.72 ms |
| the island from 2.5 km | 0.837 → 0.778 (0.766) | 0.330 → 0.309 (0.306) | 3.82 → 3.78 ms |

- Within 0.012 ms of the pass without the contour everywhere, and 0.04 ms under it at the
  stone, where the contour now leaves one layer where the map's pair had two.
- Images: 47 pixels of the capture batch's island view and 26 of its water view change
  (ꟻLIP mean 0.00001), and at most 34 of a contour view's (ꟻLIP max 0.086).
- The valleys of #118 (1600 × 900, three rounds): the slot from 3 m 0.627 → 0.608 ms, up the
  steep river 0.696 → 0.671 ms (frame 2.086 → 2.048), the slot from 40 m unchanged.
- Tried and dropped: the contour's pixels in a pass of their own over the tiles that hold
  them. It kept the layered pass at 96, but the band can fill the view (0.30 ms for the second
  pass from the stone's view), and the pixels it hands over pay twice.

**The ground in tiles** (#106, 2026-10-01). The island's ground cooked as 8 × 8 tiles of 2 km
instead of one mesh of 19.6 M triangles (the same triangles, `docs/demos/island.md`). Two rounds
each at 2560 × 1440, three at 1600 × 900, the previous commit and this one alternating:

| View | frame 1440p: before → now | 900p: before → now | `geometry/cluster cull 1` 1440p |
|---|---|---|---|
| coast (the first view) | 3.11 → 2.95 ms | 1.65 → 1.54 ms | 0.160 → 0.038 |
| the stream from 16 m | 2.90 → 2.78 ms | 1.49 → 1.38 ms | 0.177 → 0.044 |
| down a river from 3 m | 2.82 → 2.68 ms | 1.48 → 1.39 ms | 0.186 → 0.060 |
| the stone at the largest mouth | 2.92 → 2.83 ms | 1.51 → 1.40 ms | 0.168 → 0.038 |
| a lake from 3 m over its water | 2.73 → 2.60 ms | 1.44 → 1.35 ms | 0.173 → 0.070 |
| the island from 2.5 km | 3.79 → 3.61 ms | 2.18 → 2.05 ms | 0.253 → 0.124 |

- The cluster cull walks each instance's DAG from its roots: one mesh of 452 000 clusters was a
  long walk for few threads, 64 tiles spread it.
- The tiles' borders keep their vertices at every level: from 2.5 km the software raster takes
  0.04 ms more (0.726 → 0.762 ms at 1440p).
- The rays' cut: 600 000 triangles over the tiles at one error, 0.349 m where the one mesh's
  was 0.312 m; `gi/probe rays` within ±0.05 ms.
- **Drawn at 2 m** (143 M triangles with the amplification's detail; the default since the
  owner's look on 2026-10-01, `--island-drawn 8` for the 8 m tiles): the frame within 0.05 ms
  of the 8 m tiles' at 1440p (two rounds each, one build after the
  other): coast 2.98 → 3.00, stream 2.79 → 2.79, down a river 2.70 → 2.70, the stone 2.85 →
  2.85, the lake 2.60 → 2.65, the island from 2.5 km 3.62 → 3.67 ms. The cluster cull takes
  0.02–0.04 ms more, the probes' rays up to 0.03 (their cut's error 0.73 m); the rest is the
  same. Pages: 4.2 GB, 0.3 GB more geometry resident.

### `island --tour` — the island demo's flight (#96, 2026-10-02)

No pass of its own: the island's passes over the tour's 70 s (4 200 frames at a fixed step,
from the steep valley over the hills to the lake and the mouth, out to sea and round), streamed
as it flies. `tools/timings.sh` runs it as "island tour" when both builds have the binary.

| | 1600 × 900 | 2560 × 1440 |
|---|---|---|
| **GPU per frame** | **1.43 ms** | **2.72–2.74 ms** |
| shading/layered (the ground) | 0.33 | 0.84 |
| gi/probe rays [compute] | 0.28 | 0.46 |
| ao/gtao | 0.08 | 0.23 |
| water/surface | 0.09 | 0.18 |
| Frame p50 / p99 | 1.43 / 2.10 ms | 2.68 / 3.67 ms |

One frame of the run takes 49 ms; no second's p99 passes 3.93 ms at 1440p.

The beaches by type (#128): no pass of their own; the contour's set of layers under its height
leaves `shading/layered` at 96 registers with no spill, 0.318–0.334 ms on the island against
0.329–0.331 (`timings.sh`, 1600 × 900). Their rule takes 82 ms at start.

The boulders where rocks gather (#130): 60 000 stones of the island's own rocks in place of
300 000 of the city's boulders, no pass of their own. The placed triangles fall from 196 G to
8.7 G, and the frame with them (`timings.sh`, 1600 × 900, three runs each):

| | before | after |
|---|---|---|
| **island (the coast)** | **1.583–1.620 ms** | **1.493–1.507** |
| gi/probe rays [compute] | 0.336 | 0.274 |
| geometry/software raster 1 | 0.164 | 0.024 |
| gi/probe blend [compute] | 0.140 | 0.100 |
| geometry/instance cull | 0.081 | 0.051 |
| **island tour** | **1.409–1.437 ms** | **1.315–1.327** |

`shading/layered` is the same (0.309 → 0.318 on the coast, within its spread). The rock sites'
map takes about 570 ms at start, the placement 60 ms as before.

The stones' normals weighed when they are cooked (#131, `--stone-normals 2`) and the rivers'
cobbles (#132) cost about 0.01 ms: the island 1.501–1.503 ms against 1.491–1.493, the tour
1.324–1.337 against 1.318–1.325.

## The cloud layer (`--clouds`, #145, 2026-10-03)

`sky/clouds`, a compute pass at half resolution (800 × 450 for a 1600 × 900 frame), 48 steps
through the layer and six towards the sun where a sample is in a cloud: **0.21 ms** on the
island's start view at a coverage of 0.5 (the frame 1.45 → 1.65 ms over 300 frames).
`sky/compose` reads its result where it draws the sky, at no cost to measure (0.022 ms either
way). The noises are baked on the CPU at start, about 0.1 s. Their shadow (`sky/cloud shadow`,
384² texels, sixteen steps each): **0.02 ms**, and the resolve's one lookup a pixel no more than
the runs' noise (the frame 1.46 → 1.70 ms with both).

Since 2026-10-03 the clouds are on by default at 0.45 (the owner's choice), so every frame of
`city-blocks`, `island` and `physics-lab` pays them, about 0.24 ms at 1600 × 900. The frames
measured before that date, quoted elsewhere in this file, are without them; `--clouds 0` gives
those frames again.

The sky's light with the clouds in it (#163): `sky/clouds over the sky` (the clouds marched along
the sky-view table's 192 × 108 directions, 384 × 108 since #164) **0.11–0.12 ms** and `sky/irradiance with clouds`
0.016 ms, both on the async compute queue behind the sky's tables. The island's start view at
0.5: the frame 1.80–1.82 → 1.90–1.91 ms (300 frames, alternating runs). On the graphics queue
after the march they cost 0.31–0.41 ms in all: the probes on the compute queue waited for them.

The night (D-046, #164; the island's start view, 300 frames, `--time-of-day 1.7` against the
day): the frame 1.90–1.93 → 1.97–1.99 ms. `sky/compose` 0.025 → 0.044 ms (the Moon's disc, the
stars from their cells, the Milky Way), the display pass 0.088 → 0.097 ms (the Purkinje shift).
The sky-view table now runs round the whole circle at 384 × 108: `sky/sky-view table` 0.028 ms
and `sky/clouds over the sky` 0.109 ms by day, both on the async compute queue and no slower
than at 192 × 108.

## `physics-lab` — the physics tick (#136, 2026-10-02)

The tick is CPU work: Jolt's step on its own threads (5 workers and the caller on the 9800X3D's
8 cores, the client's rule), then one call that reads every body's transform. `drop` at
`--fixed-step`, 600 ticks, 496 bodies (204 blocks, 100 barrels, 100 rock hulls, 92 balls, 32 of
them asleep under the floor): **0.56 ms a tick** on average, p99 0.80 ms, max 0.89 ms, while the
rain lands and up to 464 bodies are awake. The window's title shows the tick's mean and maximum
since the last title and the bodies awake; the run's are logged at exit. The frame around it:
p50 1.15 ms, p99 1.77 ms at 1600 × 900.

`--lab sea` (#138), 147 bodies, 115 awake: **1.8 ms a tick** (p99 2.3, 600 ticks). About 1.1 ms
of it is the waves on the CPU, two cascades of `Ocean::displacement` (0.53 ms each on 6 workers:
the phases, the band's rows, then the columns, each spread over the job system); the buoyancy's
pushes for the floaters, also in parallel, and Jolt's step take the rest. The ripples' cascade is
left out (0.7 ms more for centimetres).

`--lab walk` (#139), 72 bodies and the character, walking through the crates: **0.08 ms a
tick** (p99 0.22): most bodies sleep, and the character's sweep and stair test are a few casts.

`--lab drive` (#140), 73 bodies, the car and its turning: **0.06 ms a tick** (p99 0.16, 1200
ticks); the vehicle constraint's four cylinder casts and its wheels are the work. `--lab fly`
(#141), the aeroplane alone awake: **0.05 ms a tick** (p99 0.10, 1200 ticks), its four surfaces'
lift and drag a handful of products.

`--lab break` (#142), the ball let go at the first tick, 600 ticks: **0.99 ms a tick** (p99 2.0,
max 2.5), 372 bodies and 912 joints of mortar. The wall's joints ask Jolt for 30 velocity and 10
position iterations over the bricks they hold (the world's are 10 and 2), so its island costs
about three times a pile's; the cracking (the joints' loads and the bricks' transforms read in
two calls, the strain of each joint) is a few microseconds. Asleep, before the ball and after
the dust settles, the scene costs nothing.

`--lab creatures` (#143), five ragdolls of eleven parts, balls thrown every 50 ticks, 600
ticks: **0.11 ms a tick** (p99 0.21, max 0.28). Setting the 50 motors' targets is a few
microseconds; the ragdolls stay awake while their poses move. With the skinned bodies (#165;
their hulls the vertices each bone carries most): **0.13 ms a tick** (p99 0.27, max 0.38).
With their clips through the motors (#167, 2026-10-08: the clips sampled, the switches
inertialized, the mannequins' heads turned to the dogs, the dogs' balance; the same run, two
rounds to the same digest): **0.126 ms a tick** (p99 0.20, max 0.31). With the slime before
them (#179: a Jolt soft body of 258 points and 512 triangles, five iterations, hopping):
**0.180 ms a tick** (p99 0.27–0.30, max 0.44), two runs to the same digest. The tropical
island's drop in its place (#180: its bends held by constraints too): **0.237 ms** (p99
0.35–0.40, max 0.55), two runs to the same digest; `shading/jelly` (D-051) 0.043 ms in the
lab's view, 0.066 ms from 1 m before it, the frame 1.51 ms. The four flavours (four slimes):
**0.285 ms** (p99 0.48), `shading/jelly` 0.097 ms, the frame 1.58 ms. With the island's gait (kept
upright, steered apart): **0.324 ms** (p99 0.52–0.55), `shading/jelly` 0.106 ms, the frame 1.59 ms.
The jelly's tinted shadow (D-051, one more ray where the sun lights a surface in a scene with
jelly): the frame 1.66 ms, `shading/standard` 0.194 → 0.234 ms, `shading/jelly` 0.110 ms.
"A scene with jelly" was at first any scene of the city demo, whose shared material table holds
the slimes' rows: the city paid that ray and non-opaque rays everywhere, 0.2–0.35 ms, until the
flags read only the rows the instances draw with (#190, under the city below).
The dogs held on their spots (#167's course; their walk set right, 0.7 m/s on their legs): **0.285–0.291
ms** (p99 0.43–0.49), two runs to the same digest. `--lab course`, the two dogs on their steps
and ramp, guided and their paws planted by IK: **0.095 ms a tick** (p99 0.16–0.17), the frame
1.63 ms. With their foot-down events (eight rays a tick, a print drawn at each of the last 96
footfalls): **0.100 ms** (p99 0.15), the frame 1.64 ms.
`--lab flyer` (#184), three gulls each with five flying surfaces posed by its clip: **0.048 ms a
tick** (p99 0.11), the frame 1.44 ms.
`--lab yard` (#185), the course's dogs on the plain floor pressing their footfalls into two beds
of 43 600 heights (sand and snow): **0.113 ms a tick** (p99 0.19), the frame 1.72 ms. On the GPU
the beds are two displaced meshes of 86 000 triangles each: `skin/vertices` 0.011 ms for 130 000
vertices (the dogs' and the beds'), `skin/blas` 0.107 ms for the four structures. Their heights
go up every frame: 349 KB. With mud and the car (#186: six beds, 146 000 heights, the car
crossing its three on its autopilot, each wheel on a bed pressing every tick): **0.134 ms a
tick** (p99 0.26), the frame 1.81 ms; `skin/vertices` 0.021 ms for 206 000 vertices,
`skin/blas` 0.130 ms. The heights now go up only when a bed changed (and once more after):
584 KB at a time, 160 KB a frame on average over 1 200 frames. With the car's beds as ground
(#187: Jolt height fields set again where they changed, the wheels cast against them, a
rolling resistance): **0.236 ms a tick** over 1 200 (p99 0.71), 0.37 ms over the first 600 while
the car crosses; the frame 1.90 ms. The steps the car is on its beds: its four presses 0.2–0.3
ms, the height fields set again 0.1 ms (a box per wheel, only samples moved over a millimetre:
0.2 ms as one box of all four), the step 0.2–0.26 ms (0.4–0.6 ms with the grounds at the
layer's 2 cm, its wheels' cylinders cast against 2 500 triangles a step). Its mud berms smoothed
(#189: three passes over each wheel press's box before the slump, a rim three half widths wide):
**0.271 ms a tick** over 1 200 (p99 0.95), the frame 1.90 ms. Its wheels on rays and its tread
(#188): **0.211 ms a tick** (p99 0.65; a ray a wheel costs less than a cylinder cast against
the ground's triangles), the frame 1.90 ms. Its stop in its deep sand and its pull-away, its
front wheels spinning and digging in (#191, a dig a slipping wheel a tick over a box 2 m along
by 40 cm, slumped): **0.266–0.273 ms a tick** (p99 0.79–0.85) against 0.216–0.236 (p99 0.70–0.73)
for a56c474 timed alike, two runs each. The spray its slipping wheels throw (#192, the splashes'
particles without water): `splashes/emit` 0.002 ms, `splashes/advance` 0.003, `splashes/draw`
0.008 with some 3 000 grains in the air; nothing on the tick (visual only). The dogs standing on their beds
(#194, through their IK and footfalls): **0.273–0.279 ms a tick** against 0.267–0.269 for f89951d,
the more footfalls they now make (51 to 70 a bed against 16 to 18); as Jolt height fields
felt by the paws they made it 1.08 ms.

The skinned creatures on the GPU (#165), the same run, 1080p:
| Zone | ms |
|---|---|
| `skin/vertices`: 34 000 cluster vertices in 535 clusters, four joints each | 0.005 |
| `skin/blas`: five bottom-level structures of 10 000 triangles refitted in place | 0.109 |
| `movers/tlas`: the movers' top-level structure over them | 0.050 |

*2026-11-07, a skinned mesh's rays kept as cooked (`set_skin_rays`, D-012's amendment):*
`physics-lab --lab creatures` at 1920 x 1080 (9 skinned meshes), two alternated runs each: 5.17 and 5.16 ms with the rays
following, 4.94 and 4.95 ms with `--skin-rays-still`, a measure of cost only (the lab places its bodies through their joints, so their still copies stand wrong). `skin/blas` (0.28 to 0.29 ms) is gone.

The frame is 1.41 ms on the GPU (1.44 ms with the slime, a sixth skinned mesh of 4 098 vertices
and 258 joints: `skin/vertices` 0.006 ms, `skin/blas` 0.105 ms). Recording the five refits as
one build command or as five costs the same: the refit's cost is in the triangles.

Rebuilding the skinned structures instead of refitting them (#169, `FORGE_BLAS_REBUILD=N`: each
mesh's every N frames, in turn), the creatures limp from tick 60, 600 frames, two runs each:

| | `skin/blas` | `shadow/trace` | frame |
|---|---|---|---|
| the lab's view, refits only | 0.104 | 0.088 | 1.44 |
| the lab's view, a rebuild every 16 frames | 0.170 | 0.088 | 1.51 |
| the lab's view, all six every frame | 0.345 | 0.090 | 1.68 |
| on the heap (`--view=0.0,1.0,3.2,0,-25`), refits only | 0.105 | 0.123 | 1.58 |
| on the heap, all six every frame | 0.343 | 0.123 | 1.82 |

The refitted trees trace as fast as fresh ones here, so the default is refits only.

Dual quaternions (`--dual-quaternion`) and morph targets (#169): `skin/vertices` 0.008 ms
with linear blending, 0.009 ms with dual quaternions, and 0.009 ms with the mannequins' elbow
correctives (`--elbow-correctives`: 5094 morph deltas, two targets on each of three
mannequins), `--arm-pose bend`, 60 frames, the frame 1.88 ms in all three. Eight joints a
vertex (`--slime-eight`, the four slimes' 4 098-vertex drops): `skin/vertices` 0.011–0.013 ms
against 0.009, frames 60 and 100 close on the slimes, the frame unchanged (2.25–2.32 ms).

`--lab flood` (#144), the gate lifted at tick 31, 600 ticks: **0.86 ms a tick** (p99 1.1, max
1.4). Most of it is the water: 18 432 cells in two half steps (velocities carried along, the
fluxes, the slopes), on one thread; then the pushes on 39 floaters. The water's drawing is the
lakes' fresh-water shading over 36 000 triangles, inside the `water/surface` zone; its 295 KB
of samples go up with the frame's water block.

With what floats pushing the water aside (#151): **1.12 ms a tick**, against 0.90 ms for the same
run before it (measured the same day). The tick's new order without the displacement gives
1.00 ms; the rest is mostly the floaters moving differently.

`--lab dominoes` (#146), the first pushed at tick 31, 3 000 ticks: **0.21 ms a tick** (p99 0.38,
max 0.79), 332 bodies, those falling and fallen awake until the run is over.

`--lab bridge` (#147), the convoy let go at tick 31, 900 ticks: **0.11 ms a tick** (p99 0.23,
max 0.34), 52 bodies and 4 vehicles, the deck's 17 joints checked after each step.

`--lab rocket` (#148), full throttle with the stick a tenth pushed, 600 ticks: **0.04 ms a tick**
(p99 0.08, max 0.18), the rocket, its fins' and body's air and its engine worked out before each step.

`--lab tug --net 100` (#149), 600 ticks of the server and two clients: **0.12 ms a tick** (p99
0.30, max 0.66), 6 corrections of 14 ticks each at most 0.55 ms; a snapshot 6.0 KB.

`--lab space` (#150), full throttle through the crates, 300 ticks: **0.05 ms a tick** (p99 0.15,
max 0.25), the ship and 27 crates in zero g. With the sci-fi ship and its flight computer
(2026-10-03), 600 ticks: 0.061 ms (p99 0.142, max 0.196). Its frame on the GPU, at 1600 × 900:
0.55 ms, of which the starfield and the planet in view take 0.14 ms (`sky/starfield + planet`).
The ground's sky tables still run under it (about 0.14 ms) and are not used.

`--lab tank` (#156), the gate lifted at tick 31, 600 frames at 1600 × 900: the liquid's
590 000 particles take **3.0 ms a frame** on the async compute queue, four substeps a tick:
`liquid/sort` 0.24 (by cell into a second buffer, once a frame), `liquid/p2g` 1.15 (the particles'
sums to the faces, 64-bit atomics), `liquid/pressure` 1.18 (32 red-black sweeps a substep, 256
dispatches a frame at about 4.6 µs each whatever their size: latency, not work; a multigrid in
fewer passes, opt-in, saves a fifth of it at best), `liquid/g2p` 0.32, the rest 0.14; its
drawing on the graphics queue 0.20 ms
(`liquid/draw`, with the white water; its bent rays traced against the scene since, at no measurable
cost: 0.201). Unsorted it took 4.5 ms (the p2g 2.02, the g2p 1.13): the
dam break mixes the particles, and the grid's cache suffered (`--lab tank-hole`, whose particles
keep their order, took 3.1). On the first tank (640 000 particles at 1 cm):
- packing the p2g's atomics in 64 bits took it from 2.68 ms to 2.05;
- shuffling the particles, so a wave's threads meet no common face, made it 4.70 ms (the grid's
  cache lost);
- the sweeps in groupshared tiles cost 0.50 ms against 1.44 but kept the water sloshing
  (`docs/demos/physics-lab.md`).

The overlay now sums a label's zones within a frame (a substep's passes come back four times).

`--lab flood` (#162), the gate lifted at tick 31, 300 frames at 1600 × 900: the GPU's finer
layer (768 × 384 cells of 6.25 cm, two steps a tick) takes the frame **1.41 → 1.71 ms**. Its
passes take 0.15 ms (`shallow/front` 0.041, `shallow/apply` 0.039, `shallow/advect` 0.030,
`shallow/give` 0.028, the pull and the samples 0.018), the surface's draw 0.050 → 0.119 ms
for sixteen times the quads, and the rest is latency between 18 small dependent passes. Four
steps a tick took 0.78 ms in all. The frame's timestamps went from 96 to 256 a frame slot: the
layer's passes had pushed the water's zones past the end.
The splashes' foam where their drops land (#107's polish): `splashes/foam` 0.002 ms (256² cells
faded), the water's lookup `water/surface` 0.124 → 0.152 ms on the flood's layer; the frame with
the spray and its foam 1.78 → 1.86 ms.
The rings where the drops land on still water (#107's polish, 2026-10-07): `wakes/rings`
0.030–0.032 ms on the compute queue (256² cells read, at most 256 rings of 8 particles); from
the dropped barrel's view with 1 000 barrels at 2560 × 1440, the frame 4.251–4.257 →
4.275–4.279 ms against `--no-drop-rings`, two rounds of 1 500 frames.

With `--net 100` (#137) a tick runs three worlds, the server's and two clients', so it costs
three times as much: a mean of 2.0 ms. A client taken back by a snapshot (the other player's
throw) restores the server's state and runs 14 ticks again: up to 9.9 ms in that tick, three
times in 600 ticks. The clients digest their world every tick (two batched reads and a hash of
496 bodies, inside the tick's time).

`--lab models --model Sponza`, the sun's soft shadows denoised by NVIDIA's SIGMA (#172, D-049),
at noon from the courtyard (`--time-of-day 0.5 --view=8.84,1.83,0.39,66.2,8.3`), 2560 × 1440,
1 500 frames, two runs each, alternating:

| Zone | ms |
|---|---|
| `shadow/trace`: one ray a pixel to the sun's disc, the closest hit, NRD's inputs written | 0.44 |
| `shadow/SIGMA blur` | 0.14 |
| `shadow/SIGMA post-blur` | 0.14 |
| `shadow/SIGMA temporal stabilization` | 0.10 |
| `shadow/SIGMA copy` | 0.04 |
| `shadow/SIGMA classify tiles` | 0.02 |
| `shadow/SIGMA smooth tiles`, the two clears | under 0.01 |

The frame takes 3.48 ms without SIGMA (`--no-shadow-denoiser`) and 3.96–3.99 ms with it.
`shading/standard` drops 0.93 → 0.84 ms, the resolve's own ray gone. The trace costs more than
four times that ray: it looks for the closest hit, not the first.

The sun's rays start by each mesh's cut since #326 (2026-10-21), from 2 cm rather than 15 near
the camera. In the village's forest view (`--view=230,1.7,-200,90,0`, two runs each)
`shadow/trace` is unchanged, 0.406–0.409 ms before and 0.399–0.401 after: its leaf cards keep 15
cm. A game's yard of opaque grass blades, which start at 2 cm, measured 0.324 → 0.369 ms: each
ray starts among the blades and walks more of them.

The same denoiser in the other demos, 2560 × 1440, 3 000 frames, two runs each, alternating:

| View | without SIGMA | with SIGMA | `shadow/trace` | SIGMA's passes |
|---|---|---|---|---|
| `city-blocks` (the south view) | 4.01–4.05 ms | 4.69–4.75 ms | 0.22 | 0.55 |
| `city-blocks --island 7` | 3.66–3.72 ms | 3.95–3.96 ms | 0.14 | 0.19 |

In the city SIGMA's blur and post-blur take 0.20–0.22 ms each, against 0.14 on Sponza. Its tile
classification skips only the tiles with no penumbra; the city's view probably has fewer of
them (not measured).

AMD's FidelityFX shadow denoiser in SIGMA's place (#173, `--shadow-denoiser ffx`), 2560 × 1440,
two runs each (zones; the frames' totals were disturbed by a build running beside them):

| View | `shadow/trace` (first hit) | `shadow/FFX classify` | `filter 1`, `2`, `3` | `pack` |
|---|---|---|---|---|
| Sponza (1 m probes) | 0.30 ms | 0.11 | 0.10, 0.08, 0.07 | 0.02 |
| `city-blocks` (the south view) | 0.21 | 0.11 | 0.10, 0.09, 0.09 | 0.02 |
| `city-blocks --island 7` | 0.14 | 0.06 | 0.04, 0.04, 0.04 | 0.01 |

FFX costs 0.39 ms in Sponza and the city against SIGMA's 0.44 and 0.55, and its trace stops at
the first hit: 0.30 ms in Sponza against the closest hit's 0.44.

A room's probes 1 m apart instead of 4 (#175), the same number of probes, Sponza's first curtain
view at noon, 1600 × 900, 616 frames: the frame 2.24 → 2.41 ms, `gi/probe rays` 0.90 → 1.02,
`gi/probe blend` 0.26 → 0.31.

The particles (D-064, #271) in the smoke yard (`--lab smoke --fixed-step`), 1600 × 900, the first
360 frames, at most 492 particles alive (three chimneys' plumes, the fire's smoke and embers, a
walker's dust):

| Zone | ms |
|---|---|
| `particles/draw` (the smoke from the baked flipbook) | 0.085 |
| `particles/advance [compute]` (a sun ray a particle) | 0.005 |
| `particles/emit [compute]` | 0.001 |
| `particles/lamps [compute]` (only a scene that asks: `Look::particle_lamps`) | 0.001 to 0.03 |
| `holograms/draw` (only a scene with pictures of light: `Running::holograms`; not in this yard: 5,831 triangles, 42 pictures on the private district's path at 2560 x 1440) | 0.009 |

The frame was 1.65 ms (best of three). The puffs are fill-bound: the plumes' overlapping sprites
cost the draw, and the flipbook's are larger with four reads each (the procedural puffs drew in
0.022 ms, the frame 1.59). It has no sorting yet. The flipbook bakes once in about 2 s and loads
from the derived cache in 1 ms.

With a grinder's sparks added (2026-10-18: 45 a second that meet the scene, drawn as streaks;
832 particles alive at most), `particles/advance` takes 0.018 ms. Each spark traces a ray a
step, and two more for the normal where it meets a surface. `particles/draw` stays at 0.085 ms
and the frame goes to 1.72 ms. The fire's flames added the same night (16 a second from the
baked fire, 927 particles alive at most) leave both where they were. The fire's atlas bakes with
the smoke's on the first run (about 6 s for both), then loads from the derived cache.

The lamps (D-065 step 1, #270) in the sharpness room at midnight (`--lab lamps --time-of-day
1.5`), 1600 × 900, 400 frames, best of three, against the same room unlit:

| | `shading/standard` | frame |
|---|---|---|
| unlit (`--lab room`) | 0.162 ms | 0.84 ms |
| three lamps, three shadow rays a pixel (step 1) | 0.480 ms | 1.58 ms |
| the same with the probes lit and the picks (steps 2 and 3) | 0.521 ms | 1.61 ms |
| the same, the strongest lamp with two rays | 0.638 ms | 1.74 ms |

About 0.1 ms a lamp over the whole view at this size. Every pixel in a lamp's reach traces its
ray. The clustered lists and one ray a pixel to a lamp picked by its contribution are what bound
that cost in a view of many lamps (D-065).

The village's lamps (D-065 steps 2 and 3), in the hall view of `tools/map-check.sh` at 22:00
(`city-plan --village 600 --time-of-day 1.333`), 1600 × 900, TAA, 240 frames. 325 lamps are on and
the frame keeps the 64 nearest. A pixel takes its room's light list: the three strongest lamps
(the first with two rays) and one picked from the others, five shadow rays at most.

| | `shading/standard` | `gi/probe rays` | frame |
|---|---|---|---|
| the lamps' light off (`--no-lamps`), best of three | 0.47 ms | 2.17 ms | 4.29 ms |
| looping over the frame's 64 lamps, every ray (one run) | 1.40 ms | 2.42 ms | 5.46 ms |
| the rooms' light lists, four rays at most (one run) | 0.99 ms | 2.36 ms | 4.72 ms |
| the same, the strongest lamp's two rays, best of three | 0.96 ms | 2.25 ms | 4.86 ms |

The loop over all 64 lamps cost 0.5 ms before a ray was traced. A pixel's region lookup costs
0.05 ms. Each probe ray's hit takes one lamp and one shadow ray: about 0.1 ms. Measured best of
three, the lamps cost the hall 0.57 ms. The strongest lamp's second ray halves the noise of its
penumbrae under TAA (below); in the lab's room, where three lamps cover the whole view, it costs
0.12 ms (`shading/standard` 0.52 → 0.64 ms).

The lamps' penumbra filter (D-065, 2026-10-18): their shadow rays move out of the resolve into
"shadow/lamp rays", and "shadow/lamp filter" averages the share of their light that reaches each
pixel. 1600 × 900, TAA, 300 frames, best of three:

| | `shadow/lamp rays` | `shadow/lamp filter` | `shading/standard` | frame |
|---|---|---|---|---|
| the hall at 22:00, the resolve's rays (before) | | | 0.95 ms | 4.88 ms (serial 5.03) |
| the hall at 22:00, the filter | 0.64 ms | 0.16 ms | 0.65 ms | 5.33 ms (serial 5.49) |
| the lab's lamp room, before | | | 0.66 ms | 1.84 ms |
| the lab's lamp room, the filter | 0.30 ms | 0.15 ms | 0.39 ms | 2.02 ms |
| the smoke yard's fire at midnight, `--no-lamp-filter` | | | 0.43 ms | 2.04 ms |
| the smoke yard's fire at midnight, the filter | 0.13 ms | 0.11 ms | 0.28 ms | 2.12 ms |

- **The hall:** +0.45 ms with the async queue, +0.46 ms serial (`FORGE_ASYNC=0`), where the
  passes simply add up.
- **The rays pass** spends 0.19 ms before its first ray: the surface rebuilt from the visibility
  buffer, its region, the picks. Its rays take 0.45 ms. The Vogel points in their place cost the
  same, so the stratified table's points are not less coherent.
- **The resolve** keeps 0.14 ms of its lamps: the region again and the exact, unshadowed sum.
- **The filter** (8 × 8 groups, a 14 × 14 tile in groupshared memory):
  - a 4 × 4 box, 0.08 ms, left 4-pixel steps on the penumbrae;
  - the 7 × 7 tent took 0.23 ms as first written, 0.055 ms of it the taps without their edge
    weights. With the weighted shares in the tile, the plane test as one dot product and no
    branch, 0.16 ms.
  - Packing the normal and region into one word made it slower (0.18 ms): the filter is bound by
    its arithmetic, not by its tile's reads.

The lamps' penumbra spread (D-065, 2026-11-07): "shadow/lamp spread" averages the filter's share
over 5 × 5 taps 4 pixels apart, every pixel the lamps light. In the private district's bar
(2560 × 1440, DLSS Quality, so 1707 × 960 inside, 240 frames, one run), it takes 0.14 ms;
"shadow/lamp rays" 1.12 ms and "shadow/lamp filter" 0.26 ms are unchanged. The frame was 15.7 ms.

## `city-plan` — a city's plan in 3D, measured on the private sandbox's city (D-059, 2026-10-11)

RTX 5070 Ti, 1600 × 900, TAA, 600 frames, a city of 37 506 masses (1 257 of them in the kit
within 1 km: 85 M instanced triangles), 85 615 trees and 1 million people. Two views: at street
level by the harbour with the people at 17:00, and the oblique overview of the same place.

| | Street, people | Overview |
|---|---|---|
| GPU frame | 2.45 ms (2.37 at midday) | 3.94 ms (3.87) |
| CPU frame (without the wait) | 1.78 ms | 1.25 ms |
| `cpu/declare passes` (the crowd's figures and movers included) | 1.29 ms | 0.76 ms |
| p50 / p99 frame | 2.45 / 3.29 ms | 3.95 / 4.72 ms |

Remeasured late afternoon, after the smooth shore, the boarding areas, the squares' borders, the
kerb arcs and the smaller street trees: the GPU frames within run-to-run spread (one run each).
The overview's `cpu/declare passes` rose from 0.44 to 0.76 ms: the stops' screens and the
crowd's nearest-first slots, both set every frame; small, to watch.

The largest passes:
- **Street:**
  - `gi/probe rays` 0.58 and `gi/probe blend` 0.51 ms: 46 % of the frame;
  - `shading/standard` 0.38, the first cluster cull 0.27, `shadow/trace` 0.25, `movers/tlas`
    0.24 (the crowd's 2 400 slots and the trams), `sky/clouds` 0.23.
- **Overview:**
  - the first cluster cull 0.93 and the first software raster 0.67 ms: the kit's thin details
    seen from 150 m, small triangles in the software rasteriser;
  - `shading/standard` 0.44, the probes 0.69.

Nothing needs work now (the owner's rule: profile now and then, deep optimisation later unless
something stands out). Two things to watch:
- **The probes:** half the street frame.
- **The kit from afar:** its thin details (louvres, railings, mullions) fill the software
  rasteriser. The far forms of the trim-sheet study would cut both that cost and the shimmer.
  - *2026-10-15:* the railings as gratings (`--railing-cards`) took 0.11 ms off the software
    raster from the overview, but any cut-out row costs every cluster and every ray (#265):
    - at street level, 2.19 → 2.32 ms;
    - from the overview, 4.77 → 5.20 ms (`meshlet pass 1` 0.40 → 0.93).

    The rays now loop only over the instances with cut-out or jelly rows (#265): with the
    cards, 2.28 ms at street level and 5.19 ms from the overview. The raster's cost remains,
    so the cards stay off by default (`research/trim-sheets.md` §2.9).
  - *2026-10-16, the raster half (#265, 27dc59e):* the cull lists the cut-out clusters apart,
    and each raster runs over its own list. The sandbox, 600 frames, best of three, without
    and with the cards:
    - from the overview, 5.05 → 4.97 ms (`meshlet pass 1` 0.43 → 0.47);
    - at street level, 2.43 → 2.54 ms (`meshlet pass 1` 0.09 → 0.12): what is left is the
      rays' loop over the railings' instances.

    The village's leaf cards (#266) gained most: `meshlet pass 1` 1.80 → 1.19 ms from the air
    and 1.11 → 0.53 ms along the road, the images unchanged to the pixel. The batch is
    unchanged too (240 captures, both paths), and its timings move by under 0.04 ms.
  - *2026-10-18, a room's cascade claims only what its probes cover (D-068, #283):* where few of
    a room's probes stand among the eight (a window's recess, by a wall), the next cascade fills
    the rest. The map check's views at its hour, 240 frames, best of three, d75f4c70 against
    the change: `shading/standard` the room 0.613 → 0.625 ms, the hall 0.646 → 0.743, the
    landing 0.575 → 0.583. The frames' totals moved with `gi/probe rays`, which varies by
    0.3–0.7 ms from run to run here.
  - *2026-10-17, the probes' regions (D-068):* a surface in a house is lit by its room's probes
    only, and a room's probes see out through its windows. The map check's views at its hour,
    240 frames, best of three, c963e68 against D-068:

    | View | Before | After | `gi/probe rays` | `shading/standard` |
    |---|---|---|---|---|
    | the room | 3.67 ms | 3.85 ms | 1.83 → 2.00 | 0.36 → 0.38 |
    | the hall | 4.05 ms | 4.26 ms | 2.02 → 2.18 | 0.37 → 0.38 |
    | the green | 4.40 ms | 4.57 ms | 2.39 → 2.53 | 0.50 → 0.53 |
    | the landing | 4.19 ms | 4.39 ms | 2.31 → 2.49 | 0.37 → 0.37 |

    The city has no regions: its default view 3.02 → 3.07 ms (`gi/probe rays` 0.80 → 0.81,
    `shading/standard` 0.45 → 0.42), best of three. The first build cost the room 0.28 ms:
    - the region's lookup at every probe ray's hit, 0.14 ms: a probe outside every house now
      takes its hits for the outside's;
    - a second copy of the lookup, every probe's where the region's found none, about 0.1 ms
      in the rays: a ray's hit now takes its region's probes alone (no bounce in a house where
      none stands near), and only the shading keeps the second copy;
    - the room probes' rays through the windows' glass, 0.03 ms.
  - *2026-10-17, the lookup keeps the probes in front in room-sized cascades:* in a cascade of
    cells 1.5 m or finer, a probe in front of the surface is skipped only under 1 % of trilinear
    weight (#70's 5 % elsewhere). DLAA, 600 frames, best of three, the old lookup against the new
    on the same build:
    - the room with the corner leak, 3.63 → 3.77 ms;
    - the hall's door, 4.09 → 4.32 ms;
    - the green, 4.65 → 4.81 ms.

    The city (`tools/timings.sh`, cascades from 4 m): 2.910 → 2.922 ms, the meshlets unchanged.
    Lowered in every cascade, the same rule cost the city 2.86 → 3.08 ms (`shading/standard`
    0.377 → 0.474 ms, `gi/probe rays` 0.749 → 0.833: the rays' hits read the same lookup) and the
    meshlets' `shading/standard` 0.086 → 0.101.
  - *2026-10-17, the village's probes 1 m apart:* six cascades from 1 m (the coarsest 32 m
    apart), 128 rays: a probe's sunlight no longer comes through a room's wall. DLAA, 600
    frames, best of three:
    - the room with the leak (`--view=-20.9,1.9,-64.5,-177.0,-5`), 3.41 → 3.63 ms;
    - the hall's door (`--view=80.47,2.22,-170.69,357.1,-40.7`), 3.71 → 4.10 ms;
    - the green, 4.63 → 4.65 ms.

    The map check's views, one run each: +0.1 to +0.45 ms indoors and along the streets (the
    landing 3.26 → 3.72, the room 3.03 → 3.33), the air and the green unchanged.
  - *2026-10-17, the probes' rays through the leaves:* a probe's ray keeps a cut-out it meets (a
    leaf card, a railing) a quarter of the time (`PROBE_LEAF_KEPT`), so a crown no longer leaves
    a dark blot on the wall beside it. The village, 600 frames, best of three:
    - the green (`--view=12.9,1.7,-226.0,176.1,-5`), 3.56 → 4.12 ms;
    - the garden view, 3.17 → 3.57 ms;
    - from the air, 4.06 → 4.08 ms.

    With every leaf passed (the blot gone entirely) the green took 4.49 ms and the garden 3.91;
    with half of them kept, 3.88 and 3.39, the blot halved.
  - *2026-10-17, the village's probes 2 m apart:* six cascades from 2 m, 128 rays. Inside a
    house at the hall's door (`--view=80.47,2.22,-170.69,357.1,-40.7`, DLAA, frame 200):
    - 4 m and 256 rays, 3.80 ms;
    - 2 m and 256 rays, 4.50 ms;
    - 2 m and 128 rays, 3.70 ms.

    `gi/probe rays` is 1.1–1.3 ms at 128 rays against 1.9–2.1 at 256 (#274's measures). The
    hall's pixels changing between frames 10 apart go from 15 000 to about 100.
  - *2026-10-16, the village's probes:* 256 rays a probe on the village's maps, where the
    houses are walked into: with 128, a hall lit through its door pulsed (#272). Along the road
    3.73 → 4.51 ms, `gi/probe rays` 1.43 → 2.07 ms (best of three); the map check's views
    3.0–4.5 ms. The city keeps 128.
  - *2026-10-15, end of day* (the sandbox at 15:00, TAA, 600 frames, best of three):
    - the street start, 2.21 ms; the default overview, 4.76 ms;
    - the morning's figures, with the rooms behind the windows already in, were 2.19 and
      4.77 ms;
    - the court benches, the bike racks, the markets and the shops' rooms cost nothing
      measurable;
    - the street at 21:00 with the probes (#254's fix, the lamps lighting through them): 2.21 ms,
      as by day.
  - *2026-10-18, the clear glass over the houses' rooms (D-065's part 4):* the map check's views
    at 15:00 (one run each):
    - `glass/requests` takes 0.011–0.018 ms and `glass/draw` 0.004–0.006 ms.
    - `glass/reflections` takes 0.035–0.141 ms. The most is in the street view of a house's
      front, from its windows' mirror rays. It is a full-screen dispatch whose other pixels
      return at once.
    - *2026-12-12, the sheers and the panes' order (D-080 step 2):* the house front at 15:00
      on the laptop (RTX 5060), a still camera: `glass/draw` 0.098 ms with the sheers and 0.095
      without, `glass/requests` 0.022 ms either way. Sorting the village's 1 342 pane triangles
      each frame does not show on the CPU (`cpu/declare passes` 3.41 and 3.34 ms).
    - *2026-12-13, the curtains (D-080 step 2):* the house front at 21:00, the laptop
      power-capped: `glass/draw` 0.107 ms with and without them, `glass/requests` 0.025.
    - *2026-12-25, the street cubes in the panes' mirror without rays (#464):* the house front
      at 15:00 on the laptop, the tier without rays, 800 x 450, one run each: `glass/draw`
      0.023 ms without them (`r.glass.cubes 0`) and 0.043 ms with.
    - *2026-12-26, the panes' light without rays (#465):* the same view. A new pass,
      `gi/height panes`, marches the heights for each pane of the glass (16 directions a pane a
      frame): 0.022 ms for the village's panes; `glass/draw` 0.044 ms.
  - *2026-10-18, ReSTIR DI and the street lamps (D-065):* the village at 22:00 under DLAA, the
    serial frame (`FORGE_ASYNC=0`), best of three.
    - **`--lamp-restir`, every lamp by ReSTIR, in the hall:** `shadow/lamp restir` takes
      0.50 ms where `shadow/lamp rays` and `shadow/lamp filter` took 0.64 + 0.17 ms, and
      `shading/standard` falls from 0.61 to 0.48 ms. The frame is 5.51 ms against 5.96.
    - **With `--all-lamps` (325 house lamps and 98 street lamp heads):** ReSTIR +0.12 ms in the
      hall and +0.18 ms on a house front; the light lists +0.54 ms on the house front.
    - **`--street-restir`, the street lamps by ReSTIR beside the light lists:**
      - a lamp-lit street costs 8.55 ms against 7.27 (`shadow/lamp restir` 1.10 ms,
        `shading/standard` 1.19 against 0.86);
      - the hall 6.65 against 6.24 ms (the pass 0.21 ms, most of its pixels returning at
        once).
    - The street lamps as lamps by default (in the light lists, their glow left out of the
      probes) cost nothing measurable beside the lists' other lamps.
  - *2026-10-31, every lamp by ReSTIR DI, denoised (#372, D-065's amendment):* the Bistro's night
    view at 1600 × 900 under DLAA, the probes, the mean of 298 frames of one run:
    - the 64 nearest by the light lists (the default): 15.1 ms, the lamps' passes 5.7 ms
      (`shadow/lamp rays` 2.6, `shadow/lamp filter` 0.5, `shading/standard` 2.6);
    - every lamp by the lists (`--all-lamps`): 22.6 ms, the lamps' 10.2 ms (4.6, 0.5, 5.0);
    - every lamp by ReSTIR (`--lamp-restir --all-lamps`), its light and highlight denoised:
      17.5 ms. `shadow/lamp restir` 2.8 ms (it works out each pixel's material, as the resolve
      does), `shadow/lamp REBLUR` (NRD's diffuse and specular denoiser, its own instance)
      1.35 ms, `shading/standard` 0.8 ms. Undenoised it took 15.1 ms (the pass 1.8 ms); the
      diffuse light alone denoised, 15.9 ms.
    - **The default since #372** (the owner's go): the light lists keep every lamp whose light
      reaches within 50 m of the camera (512 at most), so the Bistro's night is the second row's,
      22.1 ms; the village at 22:00 pays nothing measurable (its street 7.79 → 7.80 ms, a room
      7.85 → 7.90, the landing 7.38 → 7.40), its rooms' lamps each their own list.
  - *2026-10-19, the grime at the walls' feet (D-074's decals):* the village at 15:00 under DLAA
    at 1600 × 900, the house and junction views of the map check, three runs each way,
    alternating with `--no-decals`: `shading/standard` 0.804 → 0.830 ms on the house front and
    0.890 → 0.925 ms over the junction from 12 m up. Grid columns of 2 m (0.839–0.846 ms on the
    house front) and 8 m (0.840–0.844) cost more than 4 m.
    With the stains and cracks on the paving (1 210 decals), two runs each way: 0.816 →
    0.863–0.869 ms on the house front, 0.905 → 0.968–0.971 ms over the junction.
  - *2026-11-05, the colour decals' normal maps (D-074):* the private district's benchmark path
    (2560 × 1440, DLSS Quality, 5 000 frames, 132 of its 329 decal kinds with a normal map):
    `shading/standard` 2.180 → 2.207 ms, the frame 14.448 → 14.446 ms. Its decals as a whole
    cost 0.35–0.39 ms (`--no-decals`: the frame 13.68 → 13.33 ms, `shading/standard` 2.157 →
    1.767). A scene without decal normal maps draws to the bit as before.
  - *2026-11-05, the lamps' shadows in the fog (D-099's option, `--fog-lamp-shadows 4`):* the
    same path, 5 000 frames each: `fog/light` 0.449 → 0.497 ms, the frame 14.487 → 14.517 ms
    (p99 16.41 → 16.47). The bar's views at 1600 × 900: `fog/light` +0.05 to 0.07 ms.
  - *2026-11-05, 32 decals a column (D-074, #393):* the same path: `shading/standard` 2.225 →
    2.234 ms, the decals' places left out of their columns 749 → 77.
  - *2026-11-05, the colour decals' roughness maps (D-074, #393):* the same path, two runs each
    way alternating (114 of the 329 decal kinds with a map): the frame 15.082 / 15.087 → 15.102 /
    15.084 ms, `shading/standard` 2.271 / 2.262 → 2.264 / 2.268, no measurable cost. The machine
    swung the whole path by 0.4 ms between runs of one setting that hour.
  - *2026-10-19, the street lamps beyond the set (#284):* the village at 22:00 under DLAA, EV 3,
    receding from the junction 12 m up for 100 m (3 000 frames, the mean): `shading/standard`
    1.026 → 1.072 ms and the frame 4.916 → 4.955 ms with the far lamps (`--no-far-lamps` the
    base); every lamp shadowed instead (`--all-lamps`) 6.331 ms, `shading/standard` 1.629 ms and
    `shadow/lamp rays` 0.770 ms.
  - *2026-12-12, the street lamps at four times their light (D-080's step 2):* the village at
    21:00 and midnight, 1600 × 900, DLAA, RTX 5060 Laptop, four views (the junction, the main
    street, the green, a house front). With each lamp's light let go at 0.2 lux
    (`STREET_LEAST_LUX`, the reach it had) `shadow/lamp rays` reads 1.60 to 2.69 ms, where it
    read 1.60 to 2.68. Let go at the other lamps' 0.05 lux, twice as far, it read 2.77 to
    3.35 ms: every pixel of the street within reach of more lamps.

## Loading `city-plan`: the village and the city (#274, 2026-10-16)

The time from the process's start to the end of its loading screen (the log's
`forge_app::loading: loaded`), and to its window opening. `tools/load-time.sh city-plan
--village 600` takes three runs under the GPU lock and prints the best; `--fresh` runs each
on a fresh cache (the shaders compile, the meshes cook), the tree's own cache set aside and put
back. Ryzen 7 9800X3D (8 cores, 16 threads), RTX 5070 Ti, NVMe. The machine was shared (a game,
another session's builds): best of three, the base build's runs taken in turn with the change's.

| | Base (a705dd3) | After |
|---|---|---|
| The village (`--village 600`), warm | 4.53 s | **1.15 s** |
| The village, fresh cache | 32.9 s | **9.4 s** |
| The city (4 km), warm | 23.6 s, the window at 11.0 s | **4.44 s**, the window at 0.7 s |
| The city, fresh cache | 52.0 s | **15.1 s** |

Where it went, and what changed:
- **Shaders on a fresh cache.** A program's first start has no list of its shaders to compile
  ahead: the village compiled its 57 entries one after another as it asked for them, 26 s of
  its 34. The warm-up now compiles every entry the shader files declare when there is no list,
  on all the cores but two (four threads before): 149 entries in 7–13 s, the cost of a fresh
  village start now. One entry that fails no longer stops its thread's share. (`slangc` cannot
  write a file's entries to their own SPIR-V in one run: it wants one module for them all.)
- **The procedural textures** (grass, paving, asphalt, facades, shopfronts, concrete, tiles,
  the leaf atlas): 1.4 s of one thread at both maps' starts, 0.45 s with their texels, encoding
  and mips in rows on all cores and the leaf atlas's four sprays painted at once (every
  texture's bytes unchanged: the 40 generators' outputs hashed before and after). Then kept in
  the derived cache (`textures::keep_in`, which `city_blocks::run` sets): each under its
  generator, its inputs and a digest of the generators' code, read back in about 0.1 s.
- **The city's ground, block by block** (each block's forecourt cut from the street map by
  i_overlay's booleans, then triangulated): 13.5 s of one thread before the window opened, now
  1.0 s, the blocks on all cores and laid in the tiles in their order. The triangulation was
  most of it: with the booleans alone in parallel it still took 9–13 s. Taking the largest
  blocks first changed nothing.
- **The buildings' structures** (`city::structure::structures`): 1.05 s, now 0.40 s, each
  mass's structure, its flats and each block's unreached doors on all cores.
- **The meshes' cluster DAGs** (the city's 783: its tiles, its kit's 270 modules, the insides;
  the village's 147, with 9 species' 81 grown plants): 9.9 s of one thread for the city, 2.3 s
  for the village. Cooked side by side a third of the cores at a time (2.8–5.4 s for the
  city): the DAG builder spreads a large mesh's groups over threads of its own, and sixteen
  meshes at once took 7.6 s, starting threads and filling their tables of all the mesh's
  vertices. Its parallel map now gives each thread 16 groups at least (two groups made two
  threads).
- **The derived cache** keeps each cooked mesh under its place in the scene and a key: its
  content's digest, its cook's options and a digest of the cooking code
  (`forge_geom::cache::cook_code`). The city's 783 read back in 60–70 ms (207 MB on disk), the
  village's 147 in 0.11 s with its plants grown again (a quarter of their time; their cooking
  was the rest).
- **Behind the loading screen.** The city's plan laid out in its tiles (4 s) ran before the
  window opened; `city_blocks::run_making` makes the scene on the loading thread, and
  `Scenario::prepare` cooks or reads its meshes there, beside a fresh cache's shaders compiled
  ahead, where the build used to wait for them.

Every image the change could touch is the same to the byte: the map check's eleven views, the
city's overview and street and the village from the air, against base builds of the same
commits.

What the warm loads spend now (each step logged: `the plan laid out in its tiles`, `the plan's
meshes, on the loading thread`, `the plan's scene's steps`):

| | The village | The city |
|---|---|---|
| Before the window: the plan, its masses, trees and lamps | 0.17 s | 0.7 s |
| The plan laid out in its tiles: structures and gardens, the blocks' ground, the quays, the streets | 0.02 s | 2.2 s (0.40, 0.99, 0.22, 0.19) |
| The meshes read from the cache (the plants grown) | 0.11 s | 0.07 s |
| The device, the renderer, NRD | ~0.5 s | ~0.5 s |
| The textures read back | 0.1 s | 0.1 s |
| The tiles, the kit and the insides added | 0.04 s | 0.32 s |
| The upload and the acceleration structures | 0.20 s | 0.42 s |

Left: a fresh cache's 149 shaders (a program could compile only its own if a list came with the
sources, since done); the city's ground (1 s on all cores; kept in the cache since #345), its
quays and streets (0.4 s, triangulated on one thread) and its plan before the window (0.7 s);
the upload.

### A load profiled (#345, 2026-10-22)

`--set dev.load_profile=1` (or `dev.load_profile 1` in `forge.cfg`) profiles the start's load:
every step the activity system times (`forge_core::activity`), from the settings read to the
demo's first frame, with its thread and the bytes its thread wrote for the GPU meanwhile (every
mapped write, staging included, as the memory report counts them). The report goes to the log
and to `cache/profiles/load-PROGRAM-SECONDS.txt`, the ten latest kept and none older than a
week. A development build's: the `shipping` feature compiles the recording out.

Measured beside the night check's batch (the machine shared), warm shader cache:

| | The village (`--village 600`) | The city (4 km) |
|---|---|---|
| The load | 2.32 s | 13.18 s (its 789 meshes cooked: 8.26 s) |
| Preparing, on the loading thread | 1.70 s | 11.57 s |
| Finishing: uploads, structures, pipelines | 0.61 s | 1.60 s |
| Uploaded | 320 MiB | 1.1 GiB |
| of which the scene's tables (`building the scene`) | 117 MiB | 500 MiB |
| and the rays' structures' inputs | 100 MiB | 525 MiB |

The two threads run one after the other (the loading thread, then the finishing step's), each
spreading its own work over the job system's cores; the profile sees their steps, not the jobs.
Both maps upload every page of every mesh before the first frame (`Residency::All`), but at a
warm start the upload is a small share of the load.

**Where a long start goes: the shaders.** The village's start after an edit of `meshlet.slang`
that changes the resolve's code (a constant of the leaves' light):

| | `-O2` (as built) | `-O1` (`FORGE_SHADER_OPT=1`) |
|---|---|---|
| The start | 18.8 s | 32.3 s |
| `slangc` (the warm-up) | 7.4 s | 3.4 s |
| The finishing step | 11.3 s | 28.9 s |

- **The finishing step is the driver.** Nearly all of it is one pipeline compiled by the driver
  (`vkCreateComputePipelines`): `resolve_standard_rt_main`, 11.2 s alone. Each pipeline made is
  a step of its own now ("pipelines", by its name), which the loading screen shows while the
  driver works and the profile times. #348 has what its time is made of: removing the
  resolve's four traced parts saves 1 s of 9.3; the standard shading itself is the rest, each
  of its paths (the rows read by UV, the faked windows) about 2.5 s with its own inlined call
  of `sun_light`.
- **One `sun_light` for the standard class** (#348): its paths give their light's inputs
  (`LightInputs`) and the light is worked out once. The same image (0 pixels on the village and
  the day check's sentinels), and on the village after an edit of the resolve:

  | | Before | After |
  |---|---|---|
  | The driver's `shading standard` | 9.6 s | 5.3 s |
  | The start | about 17 s | 11.9 s |
  | `slangc`, the entry alone (SPIR-V) | 4.5 s (868 KiB) | 3.3 s (643 KiB) |
  | `shading/standard` on the GPU, best of 3 | 0.779 ms | 0.728 ms |

  The same binaries with only `meshlet.slang` swapped, 300 fixed frames under DLAA, best of
  three interleaved runs:

  | `shading/standard` (the frame) | Before | After |
  |---|---|---|
  | The village, the green | 0.780 (4.36) ms | 0.732 (4.27) ms |
  | The city from the air | 0.931 (4.10) ms | 0.789 (3.96) ms |
  | The island | 0.069 (2.92) ms | 0.070 (2.92) ms |
  | The physics lab's rain | 0.409 (2.77) ms | 0.426 (2.77) ms |

  The lab's pass, procedural surfaces only, takes 0.02 ms more: it now passes its inputs where
  it named the row's constants. The 25 others are
  near-instant, found in the driver's cache. Making each pipeline in the warm-up as its entry
  compiled (tried, then removed) only moved those 11 s there: one pipeline does not
  parallelise.
- **The resolve's lookups each once** (#348, 2026-10-23). D-078's room grids at first called the
  probes' lookup from up to five places per lookup, each a full inlined copy of the cascades'. The
  village's start after an edit of the resolve took **267 s**: `slangc` 47 s on the standard
  entry, the driver 220 s on its pipeline. Three changes, measured with a constant the driver
  had never seen:

  | The village's start after a resolve edit | Start | `slangc`, standard entry | The driver: standard, jelly |
  |---|---|---|---|
  | D-078 as first pushed (1463632a) | 267.3 s | 46.7 s | 219.8 s, 185.8 s |
  | The grids' light per side in a loop, the cascades called once | 40.6 s | 13.1 s | 23.8 s, 22.6 s |
  | The grid's eight probes in a loop, not unrolled | 38.0 s | | 20.9 s, 19.9 s |
  | The grass merged into `shade_pixel`'s shared part, one lookup in `sun_light` | **13.4 s** | 5.5 s | 6.1 s, 6.7 s |

  - **The grass path** had a whole `shade_standard` of its own, with its lighting.
  - **`sun_light`** called the mirror lookup with reflections and the plain one without. The
    mirror lookup gives the same irradiance, so one call does both.
  - **The start was 27.6 s before D-078 (5f5e7dd4).** It is half that now.
  - **`shading/standard`** (serial, three runs each): the room 0.830 → 0.755 ms, the house from the
    street 1.023 → 0.986, the main street 0.812 → 0.785, the green 0.868 → 0.862.
  - **The images:** the other scenes 0 px (the day check); the village's map views at most 96
    pixels past 2 levels (rounding in the room grids' sums, carried by the probes' bounce). A first
    version sent a house's body point whose grid probes were all inactive (a stair's mass) to every
    probe, the outside's alone with the room's retired: the stairwell 2 to 3 levels brighter. It now
    takes its grid's room's cascades, as before.
- **`-O1` costs more than it saves.** `slangc` is 2.75 times faster on the eight resolve
  variants (12.4 s against 34 s of one core), but their SPIR-V is 2 to 5 times larger and the
  driver takes 2.6 times longer on it. The optimised builds stay at `-O2`;
  `FORGE_SHADER_OPT` (1 to 3) remains to measure it again.
- **A fresh cache** (every entry compiled, every mesh cooked): the village starts in 15.8 s, the
  warm-up's 177 entries 200 s of the cores' time and 14.1 s of the start. The largest files go
  first now, `meshlet.slang`'s resolve variants among them (15.2 s before).
- **Each program's own list on a fresh cache** (`shaders/entries/PROGRAM.entries`): the warm-up
  compiles the 69 entries the village asks for rather than every one declared. The fresh start
  is 9.4 s, the warm-up 7.8 s (15.8 and 14.1 before). An entry a list lacks compiles when
  asked for. The lists are the caches' (`cache/shaders/PROGRAM.entries`, written at each
  start), copied in when they drift.
- **The city's blocks' ground in the derived cache** (item 2 of #345's plan): each block's
  ground cut off the streets and triangulated took 1.1 s of all 16 threads (15.6 s of their
  time, one park alone 0.9 s), at every start. Kept now (`city-blocks-ground`, 20 MB), keyed by
  a digest of what the cuts read (the blocks, their paths and yards, the squares' middles, the
  street ground's outlines) and of their code (`demos/city-plan/build.rs`). The step takes
  1.30 s when it makes the entry and 0.22 s when it reads it; a warm city start went from 4.5
  to 3.4 s in the profile, the same image (0 pixels, both runs against a build before).

**The preparation beside the device** (2026-10-23). Since DLAA became the default (D-070),
Streamline's start sits in front of the loading screen: the village's warm start had grown to
7.23 s, 3.12 s with FSR (Streamline not loaded). Its own log (verbose) puts 1.66 s in NGX
asking DLSS for its requirements at `slInit` and 1.7 s in NGX's start inside `vkCreateDevice`.
Neither is Forge's to change. Over-the-air updates are off, and the updater NGX runs anyway
takes 0.6 s on a thread of its own. What `run_loading` can do is start the demo's preparation (the
village laid out, its houses' insides, the meshes read) at the process's start, beside the window
and the device: it needs neither. A fresh cache's shaders compiled ahead (`slangc`, no device)
start there too, and the shell takes the same compiler. City-plan makes its plan (the site, the
plan, its masses, trees and lamps, the camera) on the loading thread too, so its window opens at
0.17 s. The load profile (`--set dev.load_profile=1`) now spans the whole start, the device's
step named. Data uploaded once is written in place where the GPU's memory is host-visible
(Resizable BAR, `Device::resizable_bar`): no staging copy in 16 MB chunks, each waited for (the
city's gibibyte took 64 of them). The village 5.25 → 4.92 s, the city 5.79 → 5.52 s; the frame and
the pixels the same.

| `tools/load-time.sh`, best of three | Before | Now |
|---|---|---|
| `city-plan --village 600` | 7.23 s | **4.92 s** |
| the same with `--set r.aa=fsr` | 3.12 s | **2.38 s** |
| the village on a fresh cache (`--fresh`; before: the preparation moved already) | 14.35 s | **9.34 s** |
| the city, 4 km (before: the preparation moved already) | 6.55 s | **5.52 s** |

The village's start now: the window at 0.17 s; the preparation done at about 1.6 s; Streamline
and the device until about 4.4 s; then the finishing (uploads, the rays' structures, pipelines),
0.75 s.

## Local exposure (`--local-exposure`, #275, D-067, 2026-10-17)

RTX 5070 Ti, `city-plan --village 600` at 18:00, the map check's door view (`--view=70.3,1.6,-172.9,-33.2,-3`),
240 frames, the run's averages, best of three. Local exposure is off by default.

| | 1600 × 900, TAA | 2560 × 1440, TAA | 1600 × 900, DLAA |
|---|---|---|---|
| `post/local exposure grid` | 0.016 ms | 0.029 ms | 0.017 ms |
| `post/local exposure blur` | 0.015 ms | 0.015 ms | 0.015 ms |
| The read in the display pass | +0.031 ms (`temporal/sharpen` 0.102 → 0.133) | +0.082 ms (0.242 → 0.324) | +0.010 ms (`post/display transform` 0.021 → 0.031) |
| **In all** | **0.062 ms** | **0.126 ms** | **0.042 ms** |

- **The budget** was 0.1 ms at 1600 × 900, estimated at 0.04–0.08 ms; the measured costs are
  0.062 under TAA and 0.042 under DLAA.
- **The grid** reads the resolved image once, so its cost follows the pixels. The blur works on
  the fixed 64 × 36 × 64 grid and costs the same at every size.
- **Under TAA**, RCAS reads its four neighbours as shown, so the grid is read at five pixels
  rather than one: two bilinear taps a pixel, at its own luminance. The Gaussian's B-spline is
  read once, at the centre.
  - At 1440p that read is two thirds of the cost.
  - A 3D image would halve its taps: one trilinear tap in place of two, if 1440p under TAA ever
    matters. A stored gain map is excluded (D-067's patent rules).
- **Memory:** about 1.2 MB of transients, the grid's two RG16F 512 × 288 atlases and two
  64 × 36 images of the cells' means. Nothing of it outlives the frame.
- **On the dev machine's RDNA 2 iGPU** (the physics lab's yard, 1600 × 900): the grid takes
  2.19 ms and the blur 0.28 ms, in a 120 ms frame. That is 1.8 % of the frame, against 0.4 % on
  the 5070 Ti: the grid's shared-memory atomics weigh more there. Watch it on an RX 9070 XT.

## `planet` — a planet from orbit to its ground (#220, D-056, 2026-10-10)

RTX 5070 Ti, 1600 × 900, TAA, the descent held at its golden shots (`--shot`), sunny 16, 118
frames each. The tiles' pages stream through a 512 MiB pool. `docs/demos/planet.md` has the
scene.

| | Earth from orbit (400 km) | Corsica straight down (400 km) | Earth over Èze | Moon from 4 000 km | Moon on Tycho |
|---|---|---|---|---|---|
| GPU frame | 1.20 ms | 1.46 ms | 0.91 ms | 0.74 ms | 1.26 ms |
| `shading/layered` (the planet's layers and maps) | 0.28 | 0.35 | 0.29 | 0.12 | 0.66 |
| `sky/compose` (each far pixel marched) | 0.30 | 0.46 | 0.03 | — | — |
| `sky/sky-view table` + `sky/irradiance` (the camera's and the ground's) | 0.09 | 0.23 | 0.05 | — | — |
| `sky/box` (the real stars) | 0.02 | — | — | 0.06 | — |
| `sky/body` (the Moon, the Earth: a disc) | 0.01 | — | — | — | 0.02 (the Earth over Tycho) |

- **The layers since the tiles' normal maps and hex tiling** (2026-10-10, the GPU frame and
  `shading/layered` rows above): the normal map adds a fetch a pixel. The hex tiling samples
  each textured row in three hexagons per projection, the island's price for no repeats.
  - On Tycho, with hex-tiled regolith over the whole frame, `shading/layered` went from 0.22 to
    0.66 ms.
  - Over Èze it went from 0.19 to 0.29 ms, and from orbit from 0.22 to 0.28 ms.
- **The sky from high up:** the per-pixel march beyond the aerial volume (`march_beyond`, 32
  steps) costs 0.3–0.5 ms where the planet fills the frame; the ground's own tables (its sky
  light from 2 m over the ground under the camera, above 1.5 km) about 0.1 ms more. The volume's
  sub-steps for slices longer than 2 km cost nothing on the island, whose slices are all shorter.
- **Start:** the Earth's elevation loads in 0.5 s (466 MB and its pyramid), its 16K colour map in
  1.0 s (decoded at every start, its texels and mips on every thread: 4.3 s on one, #220). A
  later start takes 3.6–3.9 s, the Moon's 2.6 (8.1 and 7.9 before). The tiles cook
  about 35 a second the first time with their normal maps: 378 by Èze in 10.9 s, the whole start
  15.4 s (24 a second at midday, 19 before #220's faster tiles; `docs/demos/planet.md`, "A new
  tile"). From the cache they load in under 0.1 s. A first scene with 669 normal maps
  takes 0.84 s to build (the maps upload together, as many to a submission as 16 MiB holds), and
  the maps take 341 KB a tile. A swapped-in scene with 317 new maps: 0.58 s, 0.98 with a
  submission a map.
- **The normal maps on the GPU** (D-058, 2026-10-10; `docs/demos/planet.md`, "The normal maps on
  the GPU"):
  - `planet/normal map heights`, `planet/normal maps` and `planet/normal map mips` cost 0.25 ms of
    the GPU a map from the heights in integers (0.21 in floats at first), against
    about 50 ms of a CPU core before.
  - A frame makes at most 8 maps (about 1.7 ms). The first frame makes the first scene's 378
    (80 ms).
  - The first start's tiles now cook in 8.0 s rather than 10.9.
  - The elevation on the GPU, 703 MiB, uploads in 53 ms, and a later start's loading takes
    about 4.2 s.
  - The cold tour's cuts wait 0.40 s rather than 0.66–0.77.
- **The heights in integers** (D-058's step 2; `docs/demos/planet.md`, "The heights in integers"):
  - a height takes 571 ns on one core, against 485 in floats;
  - a fine tile's heights take 5.2 ms waited, against 3.6;
  - the first start's tiles cook in 8.2 s, against 8.0;
  - on the GPU, a tile's heights take about 0.07 ms on the RTX 5070 Ti and 8.5 ms on the AMD
    iGPU, the same bits as the CPU's;
  - the tiles cooked in flight take their heights from the GPU, at most 8 a frame: the cold
    tour's cuts wait 0.39 s, against 0.48 with the CPU's integer heights.
- **One level a tile** (D-058's step 3, measured and set aside; `docs/demos/planet.md`, "One level
  a tile, measured"): the GPU frame at 1.15–2.53 ms rather than 0.94–1.21, the software
  rasteriser 0.55–1.06 ms of it from 10 km and orbit, for a tile cooked in 9 ms rather than 37.
- **The tiles following the camera** (`docs/demos/planet.md`, "The tiles as the camera flies"):
  - **Edited in place** (#220): an edit of up to 10 tiles is ready on the worker 11 ms after it
    is asked for (18 ms at most), the two of 210 and 314 tiles on arriving at a stop 0.30 and
    0.47 s. The longest frame between changes is 2.4 ms on average; the frames that publish the
    two large edits 5–10 ms. Its `scene/edit` pass (transfer queue) runs only on the frames
    that publish an edit: 0.000 ms averaged over the tour's 40 000 frames.
  - **Whole scenes, before:** a new scene took 0.23–0.65 s on a worker for 400–675 tiles, and
    the longest frame between two swaps was 7.7–9.4 ms on average, 14.9 ms at most. It reached
    23–50 ms while each upload's staging buffer was host memory of its own; staged uploads now
    go through one buffer of at most 16 MiB (`STAGING_CHUNK` in
    `crates/forge-gpu/src/memory.rs`).

## `meshlets` — the culling bench (static view, occlusion on, LOD 1 px)

GPU **0.20 ms** (0.197 since the material classes of #20, 0.177 with one resolve pass; 0.15 with the rocks shaded in the
mesh passes): the bench resolves the
visibility buffer into a pre-exposed HDR image at a fixed EV100 of 15 and the display pass
(AgX) writes the swapchain: 20 passes, 32 image + 6 memory barriers (issue #5 added the
clear of the instance cull's look-back words and a cluster cull before each mesh pass), three transients,
25.6 MB requested in a 19.2 MB heap since the colour image reuses the depth buffer's
memory; 15 k meshlets, 1.09 M triangles (full detail, the list reserved for it since #27:
325 k meshlets, 30 M triangles, 2.27 ms in hardware and 1.15 with the software rasteriser,
which auto mode turns on there (issue #3); without occlusion 1 140 k meshlets, 106 M
triangles, 6.41 → 2.48 ms). Through the indirect-count fallback (`--force-fallback`): 0.270 ms, the draw of pass 1
taking 0.159 ms instead of 0.071; both paths and the old task path compared in
[meshlets.md](demos/meshlets.md).

## Packed cluster vertices (#218, D-055, 2026-10-09)

The pages hold each cluster's positions bit-packed on a grid the mesh shares, instead of
16-byte vertices. The shaders decode a vertex with a few more ALU and a header read.

| `--frames 600`, GPU ms per frame | Before | Packed |
|---|---|---|
| `city-blocks --fixed-step` | 2.648 | 2.655 |
| `island --shot valley --sw-raster on` | 2.286 | 2.305 |
| `island --shot mouth --sw-raster on` | 1.816 | 1.843 |
| `meshlets` | 0.240 | 0.260 |

- **The city's cluster cull** falls from 0.32 to 0.23 ms: the snapped positions cut the
  clusters a little differently.
- **The island's scene** holds 21 933 pages (2.74 GB) instead of 32 967 (4.12 GB).
- **Its start view** reads 266 pages (33 MiB) in 17 ms instead of 356 (44 MiB) in 37 ms.

## Memory — both demos (the overlay's memory group, issue #9)

The group reads `VK_EXT_memory_budget` four times per second and on every captured frame
(the query costs 8–10 µs, 3 % of this CPU frame if it ran every frame): each heap's usage
for the whole process against the budget the OS gives it. It also shows the engine's own
allocations by category, what the process holds outside the allocator, the allocator's
blocks, and the host's writes to and reads from GPU-visible memory per frame. The exit log
prints the same numbers, with the traffic averaged over the run (`memory: …`). MiB
throughout; the overlay's graph counter line stays in MB.

| | asteroids | meshlets | asteroids, Streamline build: TAA | DLAA | DLSS Quality | DLSS Performance |
|---|---|---|---|---|---|---|
| VRAM used by the process (budget 14.87 GiB) | **357 MiB** (2.3 %) | **357 MiB** | 419 | 616 | 616 | 572 |
| system RAM used by the process | 77 MiB | 13 | | | | |
| allocated by the engine | 112.9 MiB | 44.2 | 120.2 | 120.2 | 91.1 | 80.7 |
| — geometry | 39.3 | 3.8 | 35.5 | 35.5 | 35.5 | 35.5 |
| — render targets | 41.5 | 16.3 | 40.3 | 40.3 | 25.8 | 19.6 |
| — transient heap | 25.0 | 18.8 | 25.0 | 25.0 | 10.5 | 6.3 |
| — GPU work buffers | 6.6 | 4.8 | 18.8 | 18.8 | 18.8 | 18.8 |
| — per-frame data, textures, staging + readback | 0.5, 0.03, 0.00 | 0.5, 0.03, 0.00 | | | | |
| allocator blocks | 384 MiB (28 % used) | 384 (11 %) | 384 | 384 | 384 | 384 |
| outside the allocator | 50 MiB | 50 | 161 | 364 | 364 | 316 |
| uploads per frame, overlay off (full overlay) | 1.20 KiB (32.3) | 1.09 KiB (32.2) | 1.11 | 1.11 | 1.11 | 1.11 |
| read back per frame | 1.03 KiB | 0.03 KiB | 1.03 | 1.03 | 1.03 | 1.03 |

1200-frame scripted runs, exit log; the meshlets bench and the TAA build with the overlay
off. The first two columns are re-measured after issues #5, #29 and #27. #5: the culls' look-back status
words add 2.2 and 1.5 MiB of work buffers and their argument resets 0.1 KiB of uploads per
frame. Issue #29 then dropped the task-group table no shader read any more (4 B per work
item: geometry 0.56 and 0.35 MiB less, 8 B less per frame block). #27 sized the visible-cluster
list to the demand: 65 536 slots per frame slot instead of 1 M, 15 MiB less in both (it
grows when a frame drops clusters; `--no-lod` reserves the scene's finest clusters, 2.10 M
and 1.38 M: work buffers 37.1 and 24.3 MiB). The Streamline columns are from issue #9 (with
the 1 M list). The indirect-count fallback adds 2.5 MiB of draw commands at that size
(work buffers 8.5 and 6.8 MiB; 117.2 and 76.7 under `--no-lod`).

Issue #3 added the software rasteriser's samples: 11.0 MiB of render targets at
1600×900, allocated when the GPU has 64-bit atomics even while auto mode keeps the
rasteriser off. It also made the look-back words 64-bit (work buffers 8.8 and 6.2 MiB).
Issue #33 then dropped the per-cluster visibility bits and sized the work list by demand:
work buffers 4.3 and 3.3 MiB, plus a second depth pyramid (2.7 MiB of render targets). At
a million instances that is what keeps the bench at 197 MiB instead of 2 938
(`docs/demos/meshlets.md`). Issue #37 added the root list, as long as the work list: work
buffers 6.6 and 4.8 MiB (84 MiB at `--side 700` and in the city). Issue #36 stores each
cluster's own 16-byte vertices in 128 KiB pages instead of a shared 32-byte vertex buffer
and its index lists: geometry 39.3 and 3.8 MiB (13 % more, the vertices on cluster borders
stored once per cluster). Issue #92 adds the list of the clusters pass 1 leaves to pass 2
(512 KiB per frame slot to start) and a third run of the cluster culls' status words: work
buffers 19.96 → 21.76 MiB for the ballad, 5.15 → 6.34 for the bench, 127.8 → 145.9 for the
city. The city's first frames, before instance occlusion's auto mode turns on, leave 820 k
clusters to pass 2 and grow its list to the 8 MiB cap per slot. Since #333 the cap is 32 MiB a
slot (4 M clusters): a game's yard of leaf cards left 1.8 M, and past the cap pass 2 walks pass
1's work items again. Forced over a lower cap, the village's forest view (579 k) took 0.479 ms in
cluster cull 2 instead of 0.149. In the game's yard (1.80 M left to pass 2), cluster cull 2 went
from 1.08 to 0.37 ms and the frame from 6.24 to 5.65 ms, with an identical image. The city's
first frames now grow the list to 16 MiB a slot.
**Verdicts:**

1. **The allocator's block size, not the data, sets the VRAM figure.** `gpu-allocator`
   reserves 256 MiB device blocks and 64 MiB host-visible ones. Each demo holds one of each
   in VRAM (per-frame data sits in Resizable BAR memory, so its block is device-local too),
   plus a 64 MiB system-memory block when something reads back. The meshlets bench's 30 MiB
   and the ballad's 94 MiB both come to 357 MiB. That is harmless on a 16 GB card. The
   in-house TLSF layer of D-018 sizes its pools to what is resident when streaming arrives
   (Phase 9).
2. **Outside the allocator: 50 MiB.** The three 1600×900 swapchain images are 16.5 MiB, the
   rest is the driver. Loading Streamline adds 111 MiB even while the TAA runs. The DLSS
   feature adds 203 MiB at a 1600×900 output (DLAA and Quality alike) and 155 MiB in
   Performance mode. The upscaler's output image (12.5 MiB of render targets) is allocated
   at start-up, even when the TAA is selected; creating it on the first switch would save
   that in the default mode.
3. **Traffic is negligible.** The renderer writes 1.2 KiB per frame: camera blocks, indirect
   arguments and statistics reset, the planet. The full overlay adds 31 KiB, because it
   rewrites its whole cell grid every frame (90 MiB/s at 2 900 fps). The ballad reads back
   1 KiB per frame (the exposure histogram and the meshlet statistics). The counters are
   there for streaming, whose budget is 64 MB per frame (D-018).
4. **The warning.** With `FORGE_VRAM_BUDGET_MB=390`, the ballad's 359 MiB is 92 % of the
   budget: the VRAM heap line and its bar turn red (capture in
   [asteroids.md](demos/asteroids.md)).

**Transient buffers** (#78, 2026-10-02; `FrameGraph::transient_buffer`,
`docs/research/render-graph-next.md`). Buffers that live within one frame now go in the
graph's transient heap, aliased with the transient images whose lifetimes they miss, instead
of one copy per frame slot. The first ones are the culls' work and root lists and their
status words: 8 192 + 8 192 + 3 168 + 611 KiB per slot in the city. City, frame 60 (the exit
log):
- GPU work buffers: 145.9 → 106.5 MiB.
- The transient heap: 43.75 MiB, unchanged. The lists take the memory the TAA colour and the
  AO images use later in the frame, and the heap equals the frame's peak of live transients
  (`load_bytes`, 44 800 KiB): the placement has no slack.
- `FORGE_GRAPH_POISON=1` fills each transient buffer with `0xDEADBEEF` after its last pass.
  The capture batch is at 0 px in the default, poison and no-alias modes.

The second migration: the visible-cluster list (16 MiB per slot in the city), its raster lists
(8 MiB), the fallback's draw commands and pass 2's rejects (8 MiB). They live until the
resolve, so they share less: the heap grows.

| City, frame 60 | before #78 | the culls' lists | and the visible lists | and the deferred instances |
|---|---|---|---|---|
| GPU work buffers | 145.9 MiB | 106.5 | 42.5 | 34.9 |
| transient heap | 43.75 MiB | 43.75 | 64.19 | 68.01 |
| both | 189.6 MiB | 150.2 | 106.7 | 102.9 |

The last column (#124, 2026-10-02): the list of the instances instance cull 1 defers to
instance cull 2, 4 bytes an instance behind its grid (3.8 MiB per slot in the city). It lives
from the first pass to instance cull 2, beside the culls' lists, so the heap grows by about its
size and the saving is the second slot's copy.

**The CPU's recording** (#78, the issue's "measure first"). `cpu/record commands` is now
three zones: `cpu/declare passes` (the demo's and the overlay's declarations), `cpu/graph
compile` (the order, the transients' layout, the barriers) and `cpu/graph record` (the
barriers and the pass bodies). 1 500 fixed-step frames, two rounds, against the commit before
the transient buffers:

| | before: record commands | after: declare + compile + record |
|---|---|---|
| city | 0.168–0.187 ms | 0.020 + 0.045 + 0.116 = 0.181–0.183 |
| ballad | 0.138–0.146 ms | 0.017 + 0.031 + 0.095 = 0.142–0.144 |

The transient buffers cost no CPU time that shows. Recording is 0.12 ms against the 0.5 ms
of pass bodies `docs/research/render-graph-next.md` sets as the gate for parallel recording,
so that stays unbuilt.

## `forge-audio` — the mixer (#267, 2026-10-16)

The sound system's audio-thread work, measured headless (`cargo run --release -p forge-audio
--example audio-render -- bench`): the time the mixer takes to render one second of sound, on one
thread of the Ryzen 7 9800X3D, the best of three runs of 10 s while three other sessions shared
the CPU. Each voice is a looping mono sound at a pitch between 0.8 and 1.25, placed 2 to 40 m away
and moving every 10 ms (distance curve, air absorption, the three band filters, Doppler, the
equal-power pan), into a bus; every voice sends 0.3 to a hall reverb (an 8-line feedback delay
network) on an aux bus; the master ends in the look-ahead limiter. Blocks are 256 frames, 5.33 ms
at 48 kHz.

| Voices | ms a second of sound | Share of a core | Mean block | Longest block |
|---|---|---|---|---|
| 0 (the limiter and the buses) | 0.27 | 0.03 % | 1.3 µs | 4 µs |
| 32 | 12.1 | 1.2 % | 64.5 µs | 137 µs |
| 64 | 24.6 | 2.5 % | 131 µs | 264 µs |
| 128 | 45.2 | 4.5 % | 241 µs | 418 µs |

About 1.9 µs a voice a block (7.4 ns a voice a frame): the Hermite interpolator, the band filters
(three biquads, six while their gains crossfade), the pan's ramp and the bus and send sums. The
default budget of 64 voices takes 2.5 % of a core, so a mix thread at 128 voices still leaves 95 % of
each block's 5.33 ms. Runs while the other sessions build come out up to 25 % slower.

The decode thread's side, a second of stereo at 48 kHz decoded whole (the best of 30): WAV
(16-bit) 0.01 ms, Ogg Vorbis at 128 kbit/s 1.7 ms, Ogg Opus at 64 kbit/s 1.7 ms, so a stream
costs its decode thread under 0.2 % of a core. Not measured yet: the wake-ups of a real device.

**Footsteps and impacts** are synthesised on the game thread when they happen (`foley`; the
mean of 200 walking steps of 80 kg in leather shoes, the same bench): stone 311 µs, grass
421 µs, wood 495 µs, gravel 513 µs, water 611 µs, metal 853 µs (its 1.41 s of ringing; the
toes' scuff and the variation added about 100 µs a step). Ten walkers, two steps a
second each, cost the game thread about 0.9 % of a core; a step's sound could move to a worker
if that ever shows in the frame.

**Impacts as bodies meet** (Phase 7, `physics-lab`, 2026-10-23): an impact at 3 m/s costs 0.09 ms
(stone, 1 kg) to 1.2 ms (gravel struck by 330 kg), 10 to 40 ns a sample, the heavy ones ringing
longest. `drop`'s pile coming down begins some 700 meetings a second. Making four a frame cost
0.97 ms a frame on average (1,577 sounds and 583 ms over 600 frames), more than the voices can
hold, so the lab makes the hardest one a frame, the others waiting 4 frames at most: 643 sounds,
223 ms, 0.37 ms a frame. Since 2026-10-24 they are made on the audio engine's maker thread
(`AudioEngine::make_off_thread`, started by the next frame's `update`): the game thread's share of
the same run is 2.8 ms, 0.005 ms a frame, and the samples are those made in the call.

**The ambience beds** run on the decode thread (`ambience`; ten seconds of each, the best of
three): wind at 10 m/s 1.03 ms a second of sound, rain at 2 mm/h 0.87 ms and at 20 mm/h 1.55 ms,
the full cicada chorus 3.19 ms, birds through the day 0.77 ms and at the dawn chorus 2.06 ms
(7.9 ms before their sines became a turning phasor), the sea 1.24 ms, under water 0.85 ms. All
six at once at their busiest come to about 10 ms a second, 1 % of a core; a bed asleep costs
nothing. The mixer plays each as a stream, a voice like any other. The medium filter on the
world's bus (two state-variable sections a channel, a width and a gain) is skipped while clear.

**Steam Audio's HRTF** (the `steam-audio` feature, the bench's voices through a binaural effect
each, bilinear): 32 voices 32.2 ms a second of sound (3.2 % of a core, blocks of 171 µs, 308 µs
at the longest), 64 voices 79.7 ms (8.0 %, 424 and 576 µs), 128 voices 147.8 ms (14.8 %, 788 µs
and 1.27 ms): about 4.4 µs a voice a block over the panner. The recorded birds and cicadas cost the
game thread 1.0 s once, at start (decoding and cutting five minutes of Vorbis); playing them costs
the birds bed less than making them did.

The page with the tests and the scenes is `docs/demos/audio.md`.

## `forge-net` — the replication server's tick (#268, 2026-10-16)

No frame and no GPU: the server's CPU a snapshot tick, measured by `net-replicate` (release, one
thread, wall clock around each call, on the dev machine with other sessions' builds running).
3000 people of the stand-in crowd in a 600 m square, about 490 in each client's 150 m, snapshots
at 30 Hz under 720 bytes, 50 ms and 2 % loss each way (`docs/demos/net.md`, "Replication").

| Part | Time | Verdict |
|---|---|---|
| the world: 3000 states quantised, bucketed into 32 m cells | 0.14–0.15 ms a snapshot tick | Once a tick for every client. |
| a client's snapshot: interest merged, priorities, the budget filled, the packet written | 37–43 µs | 52 µs measured inside the QUIC run, the transport's work in the same thread. |
| an acknowledgement | 1.4–1.6 µs | 60 a second a client. |
| **100 clients** | **4.2 ms a snapshot tick**, 13 % of a core at 30 Hz | The clients' snapshots are independent: they can go to the job system's workers when the server needs the time. |
| a client decoding a snapshot | 19–22 µs | The client's side, 30 times a second. |

It was 0.25 ms for the world and 118 µs a client before the interest set became a sorted vector
merged with the grid's (it was a tree map) and the blocks' bodies one buffer of bits (they were a
buffer each, copied bit by bit).

## `forge-mission` — a mission's tick (#287, D-073, 2026-10-18)

- **What was measured:** the physics lab's test mission (`fetch.ron`: three objectives, two
  places, one item, a race with a 30 s timer), evaluated once a tick on the frame thread after the
  lab's world, wall clock around the call.
- **Result:** 1.18 µs a tick on average over 1272 ticks of a real-time run, 6.1 µs at most; 1.57
  µs over a shorter run. The record's second version (the race now a wait with `fail_if`):
  1.01 µs on average over 900 fixed-step ticks, 6.9 µs at most. The village's test mission
  (`city-plan --village 600 --mission --mission-autopilot`, 2026-10-23: three objectives, two
  places, one item, no timer): 0.54 µs on average over its 2021 ticks, 5.5 µs at most.
- **Where it shows:** logged at exit ("the mission's ticks (µs) over the run"), in the village at
  the mission's end ("the village's mission ended"). The app's CPU zones are its own, so it has
  no F1 zone yet.

## `forge-fauna` in the village — its animals stepped and drawn (#269, 2026-10-23)

- **What was measured:** `city-plan --village 600 --fauna`, the green at 07:48, 1600 × 900, DLAA, 600
  frames, two runs each way.
- **Result:** the frame 5.43 → 5.64 ms on average (GPU 5.45 → 5.69 ms): four more movers' slots an
  animal (one a pose) and five an owner (one a stride), no new pass. The
  simulation is forge-fauna's 155–291 ns an animal a step at 10 Hz: under 0.1 ms of one core a
  frame.
- **Where it shows:** in the movers' share of the geometry passes; the steps are on the update's
  CPU zone.

## `forge-script` — a data file read in Luau (#292, D-072, 2026-10-18)

- **What was measured:** a synthetic 1 MB data file (12 264 records of four fields, two of them
  tables), compiled, run and converted to `Data` in the sandbox, wall clock, release build, one
  thread (`a_megabyte_of_data_table_reads_in_well_under_a_second`).
- **Result:** 92.6 ms; the state held 8.2 MB after it.
- **Where it shows:** the test prints it. The host has no F1 zone: it does not run in the
  frame yet.
- **A game script's events** (#319, 2026-10-23): `Game::timings()` gives each event's runs and
  milliseconds (the timers apart) since the last call, for a host's profile, once a demo runs a
  game script in its frame.

## `forge-nav` — fields, paths, crowds and walker edits (D-076, #317, #324, 2026-10-19)

- **What was measured:** release builds, one thread, wall clock, in the crates' tests.
- **Results:**
  - **A house's walk field:** 38 ms (a 0.10 m tile over the house and 4 m round it). A path
    over it takes 0.9 ms.
  - **Two 25.6 m tiles:** built in 34 ms. A 47 m path across them takes 8.5 ms, over 76,420
    places (dense arrays per tile; 25 ms with hash maps).
  - **A crowd step of 1,000 people (ORCA):** 0.83 ms.
  - **A door's leaf toggled among 20,189 walker pieces within reach:** 0.35 ms, against 0.33 ms
    for a step without it and 133 ms to rebuild the pieces and the walker.
- **Where it shows:** the tests print it (`a_thousand_people_step_in_a_few_milliseconds`,
  `a_path_crosses_from_tile_to_tile_as_on_one_field`,
  `a_door_toggled_among_many_pieces_costs_a_step_not_a_rebuild`). Nothing runs in a frame
  yet, except the walker and `--pursuers`, so there is no F1 zone.

## Static instances edited at run time (#323, 2026-10-21)

- **What was measured:** the village at 600 m with `--static-test`, which hides its forest
  (47,426 instances: the trees, their stand-ins and their shadow proxies) one second in, 4,096
  records a frame over 12 frames; 1600 × 900, DLAA, RTX 5070 Ti, the F1 zones' means over 210
  frames.
- **Results:**
  - `scene/static edits` (the records' copies, one a run of consecutive instances): 0.000 ms;
    4,096 copies of one record each took 0.126 ms on average before the runs were merged.
  - `scene/static cell bounds` 0.000 ms, `scene/static tlas instances` 0.000 ms,
    `scene/static tlas` (the update in place) 0.003 ms.
  - Frames without edits add no pass. With edits allowed and none made, the frame matches a run
    without them to the pixel (the updatable structure traces as the other did).
  - Without its forest the view's frame takes 3.5 ms against 4.9 ms.

## The movers' commit (#344, 2026-10-21)

- **What was measured:** a game built outside the repository, a town of 12 × 12 cells with
  35,114 movers (a grass ring of 34,890 and a pool of doors), a 1,801-step walk on foot, its own
  laps round `commit_movers`, three windows of 600 frames.
- **Results:**
  - `commit_movers`: 1.12–1.32 ms → 0.013–0.020 ms a frame. Only the movers whose transform or
    stillness changed are rebuilt, and a ring slot is written only the runs it lacks.
  - `set_movers_at`, now comparing each mover with what is staged: the grass ring's
    0.061–0.075 → 0.115–0.118 ms.
  - The app's `cpu/declare passes`: 1.67 → 0.66 ms; the frame became GPU-bound (3.74 → 3.67 ms).
- **Pixels:** the physics lab's and the sentinels' 196 captures match the accepted set.

## The cluster culls' look-back (#333, 2026-10-22)

A cluster cull's workgroup appends its survivors in workgroup order: it publishes its counts and
adds up those of the workgroups before it (a decoupled look-back). Pass 1 does it for two lists
(the drawn clusters, then those it leaves to pass 2 with the cut-out ones), and so does pass 2
with cut-outs on. The second list's look-back ran after the first's, and a workgroup published
its second counts only once its first look-back had ended. Both lists now publish together and
look back in the same rounds (`lookback_exclusive2`).

The village at 600 m, 18:00, 1600 × 900, DLAA, 240 fixed steps, async compute on. Mean of three
runs per build, alternated; ms:

| View | cluster cull 1: before → after | cluster cull 2: before → after |
|---|---|---|
| green | 0.417 → 0.392 | 0.118 → 0.115 |
| forest | 0.567 → 0.542 | 0.191 → 0.159 |
| air | 0.606 → 0.572 | 0.074 → 0.078 |
| main street | 0.395 → 0.375 | 0.092 → 0.084 |

The frame times move within their run-to-run noise (±0.3 ms). The images match to the pixel in
the green and the forest. The hall's runs differ by 3–16 pixels with the same build and by 21–24
across the builds, at most 9 levels: it is not still from run to run.

**Where the cull's time goes**, measured on the way:
- **One look-back costs ~0.03 ms a pass:** an extra look-back whose result was thrown away, on
  status words of its own, added 0.028 ms to the green's cull 1. The rest of the pass is the cull
  itself: a chain of dependent reads (work item, instance, mesh, its levels, cluster, page and
  materials, the previous pyramid).
- **Its own cost is lower than async compute shows:** the green's cull 1 takes 0.28 ms and cull 2
  0.07 with `FORGE_ASYNC=0`, against 0.37 and 0.15 beside the probe rays. That frame was 5.40 ms
  serial against 5.70 async, two runs each.
- **Tried and dropped:**
  - reading a cluster's page, materials and ladder only once its LOD and frustum tests pass:
    cull 1 +0.03–0.09 ms in every view. The reads no longer overlap the tests' arithmetic;
  - 16 work items a workgroup instead of 8: no gain (green cull 1 0.40 → 0.43);
  - 4 work items: cull 1 up to 0.06 ms slower (the air), the green mixed;
  - the cluster's record read before the group's LOD window test, to overlap it: serially, cull
    1 +0.006–0.03 ms in every view. Groups that leave at the window paid for the read.
- **Serially too** (`FORGE_ASYNC=0`, three runs each, the shader swapped on one build):
  - the merged look-back: main street's cull 1 0.393 → 0.345 ms and cull 2 0.059 → 0.049; the
    green 0.391 → 0.381;
  - the serial frame's full barriers move the waits between the passes' zones, so its absolute
    zone times differ from run set to run set. Compare within one set.
- **Registers:** 40 for the resident scene's cull, 60 for the streamed one's (`FORGE_SHADER_STATS`).

**The probe rays' own cost** (2026-10-23): their async zone times the queue while it shares the
GPU, so it reads about twice the pass's own cost. `FORGE_ASYNC=0`, mean of two runs, ms:

| View | `gi/probe rays` async | serial |
|---|---|---|
| air | 1.65 | 0.17 |
| green | 1.37 | 0.67 |
| forest | 1.99 | 1.01 |
| main street | 1.64 | 0.77 |

Serially, the forest's frame is 5.9 ms against the main street's 5.2. The extra goes to the probe
rays (+0.24), `shadow/trace` (+0.20), the probe blend (+0.10) and cluster cull 1 (+0.075).

**Tried and dropped: 32 probe rays a workgroup instead of 64**, so that a settled probe's skipped
fixed rays would leave a whole group idle instead of half of one. Images are identical, but
serially the rays don't change (−0.07 to +0.04 ms). Async, the overlap shifted: in the forest,
the blend went 0.50 → 0.75 ms, meshlet pass 1 0.63 → 0.78, and the frame +0.2 ms. Weigh a change
to an async pass by its serial time and by the frame both ways.

**The milestone's timings** (`tools/timings.sh`, 2026-10-23: the last accepted Tier 2, 17fe84ca,
against 448630c8, three runs each, ms):

| View | 17fe84ca | 448630c8 |
|---|---|---|
| city | 3.69–3.74 | 3.76–3.77 |
| city orbit | 3.90–3.92 | 3.99–4.01 |
| city fly | 3.46 | 3.53–3.56 |
| city resident | 3.66–3.70 | 3.74–3.77 |
| island | 2.94 | 2.99–3.00 |
| island tour | 2.73–2.74 | 2.79 |
| meshlets, ballad | — | within noise |

Of the island's +0.05 ms, the mirror rays' pass's full barrier (#349) takes 0.012–0.016,
measured against the same build without it. The city pays nothing for it. Most of the rest is the
async probe work (the island's rays +0.036 ms, its blend +0.018), plausibly #336's lasting-change
test; not isolated.

**The city's +0.06 ms, bisected** (the city view, a build of each commit against the milestone's,
three runs alternating):
- **Clean up to bf1aa707.**
- **2ac9777e, the grass in the visibility buffer:** about +0.02 ms although the city draws no grass.
  Its zones shift between the culls (cluster cull 1 +0.034, instance cull −0.039), which reads
  as async overlap.
- **f30c20fe, #336's noise test:** about +0.02 ms, the probe blend +0.018 for the rays' spread it
  now measures.
- **After 2d77bf81:** the last +0.015 ms, spread over #336's later steps and the rest, not split
  further.

None is a bug; the grass pass's cost without grass may be worth a look when D-075's grass is
turned on.

**Tried and dropped: the probe blend's last gaps read in parallel.** Thread 0 reads a probe's
seven last update gaps (#336) one after another, while the group's other 255 threads wait at a
barrier. Seven threads reading them before the barrier gave identical images, but the serial
blend didn't move: green 0.343 → 0.343 ms, forest 0.469 → 0.465, main street 0.407 → 0.407.
The other groups hide that wait.

**Tried and dropped again (2026-10-23, #274): the blend's parts side by side.** In the village's
main street at 15:00 (serial, about 9,100 probes updated a frame, 0.42 ms), each part taken out
in turn: every group leaving at once 0.038 ms (launching the 45,800 groups, most of them for
probes that light nothing, is not the cost); the irradiance sums −0.06; thread 0's test −0.05;
the distance lobe's `pow` −0.05. The rest is the distance sums' 196 threads × 96 rays.
- **The sums side by side** (the irradiance texels', the distance texels', the rays' statistics
  and the gaps on threads of their own, the test after one barrier): the same images to the bit
  in five views, but 0.397 → 0.427 ms, 0.466 → 0.498 in the forest. The pass is bound by its
  work, not by its waits, and a warp holding both kinds of texel runs both loops.
- **A ray's direction and distance in one `float4`** (one shared-memory load an iteration), and
  `[unroll(4)]` on top: 0.424 → 0.385–0.419 and 0.388–0.412, within the runs' spread.
A cheaper blend would change what it computes (fewer distance texels, a lobe that splats each
ray into its neighbourhood), which is a look decision.

`FORGE_SHADER_LINES=1` keeps the source lines (`-g2`) in an optimised build's shaders. A trace
opened in Nsight Graphics then shows its real-time shader profiler's samples per line (GPU
Trace's `--real-time-shader-profiler`, Blackwell `--architecture "Blackwell GB20x"`). Its
command-line export holds only the per-pass tables.

## Room probe grids (D-078, #353, 2026-10-23)

The village's rooms within 20 m each have a probe grid of their own, as far as a pool of 4,096
probes allows, and the cascades' probes in those rooms retire. The village at 18:00, serial
(`FORGE_ASYNC=0`), 600 frames, three runs each, without the grids (`--no-probe-rooms`) and with:

| View | Frame without | Frame with | Probe rays | Probe blend |
|---|---|---|---|---|
| a room (`--view=71.5,1.6,-175.1,55.9,-12`) | 4.77 ms | 4.97 | 0.83 → 0.95 | 0.38 → 0.44 |
| the hall | 5.52 | 5.64 | 0.82 → 0.95 | 0.37 → 0.44 |
| a house from the street | 5.04 | 5.29 | 0.81 → 0.98 | 0.37 → 0.45 |
| the main street | 5.28 | 5.30 | 0.80 → 0.82 | 0.37 → 0.38 |

- **The room view:** 26 grids, 3,232 probes, and 1,739 cascade probes retired (1,391 of the 1 m
  cascade's).
- **The lookup:** at first `shading/standard` took +0.155 ms in the room view. Two integer divisions
  per probe for its atlas tile, and no skipping of negligible weights, did it. Stepping the
  corners' tiles from the base probe's, and skipping as the cascades do, left about +0.02.
- **Not counted:** the probe passes run on the async compute queue, so the real frame pays less
  than the serial one.
- **Halls (2026-11-04):** a region's grids hold at most 1,024 probes (`region_probes`). The
  private district's benchmark path, 2560 × 1440 under DLSS Quality, two runs each, without the
  cap and then with it: the frame 17.30 → 17.21 ms and 17.12 → 16.51 (p50 17.58 → 17.54 and
  17.29 → 16.73); `gi/probe rays` 2.88 → 2.78 and 2.80 → 2.53. The bar's ground floor alone had
  taken 3,175 of the pool's 4,320 probes.

## The far rooms' daylight (#356, D-078, 2026-10-29)

The village's rooms with windows past the grids' reach take their windows' daylight
(`far_room_daylight` 2.7). #354's dolly (`--view=16.81,21.86,-14.47,11.3,-24.1 --dolly=5`, 373
frames, one run each): `gi/far rooms [compute]` 0.008 ms; the frame 5.571 → 5.600 ms at noon and
5.611 → 5.649 at 15:00 (the lookup of each far room's share in the resolve and the probes' hits).

With their lamps (#363, `far_room_lamps` 18, 14; 9, 7 since #376), the same dolly at midnight: `gi/far rooms` 0.019 →
0.018 ms, the frame 6.234 → 6.226 ms (one run each: no cost to tell); the rooms' sums on the CPU,
written again when the frame's lamps change.

## D-088's traced bounce (2026-10-30)

`r.gi.trace`: `gi/trace` and REBLUR's passes (`gi/REBLUR …`, NRD), both behind full barriers; GTAO
still runs. As first built, one ray for half the pixels a frame, the probes a metre apart in the
authored scenes. 1600 × 900, the RTX 5070 Ti, 300 frames, one run each:

| View | frame, probes | frame, bounce | `gi/trace` | REBLUR |
|---|---|---|---|---|
| Bistro Exterior_1 | 4.494 | 6.475 | 1.014 | 0.45 |
| Bistro Exterior_2 | 4.078 | 5.768 | 0.812 (diffuse) | 0.45 |
| Village, the map check's room | 6.090 | 7.484 | | |

The barriers cost about 0.3 ms (6.16 → 6.48 at Exterior_1). Under the bounce, 64 probe rays give
5.421 ms at Exterior_1 (D-088, next). On by default since 2026-10-30, with `gi/view reach`
(0.008–0.010 ms). The village's map check: house 5.97 → 7.78 ms, green 5.54 → 6.90, main
5.31 → 6.80, hall 6.84 → 8.00.

**Every pixel, GTAO's contacts under it, the authored scenes' probes 2 m apart** (2026-10-30, the
landing's grain and the probes' budget, D-088). `gi/trace` 1.09 → 2.16 ms at Exterior_1; GTAO
runs at 0.6 m under the bounce (`r.ao.contact`). The frame's GPU ms, one run each:

| View | the bounce as it was | every pixel | probes 2 m apart | as built |
|---|---|---|---|---|
| Bistro Exterior_1 | 6.430 | 7.383 | 5.869 | 6.883 |
| Bistro Exterior_2 | 5.706 | 6.503 | 5.133 | 5.903 |
| Village, the room | 7.161 | | | 7.822 |
| Village, the main street | 6.301 | | | 6.896 |
| Village, the landing | 6.38 | | | 6.83 |

The village keeps its probes a metre apart. The other levers on the probes, measured and left
(fewer rays, a slower cadence, a smaller finest cascade), are in D-088. The map check after
#308's village and this: house 8.27 ms, green 7.04, main 6.84, hall 8.55, room 7.88.

**The surface cache under the bounce** (`r.gi.cache`, off by default, D-088, 2026-10-30): three
passes on the async compute queue before `gi/trace`, `gi/cache age`, `gi/cache rays` and
`gi/cache blend`, over a pool of 65,536 entries (5.2 MB, the index 9.4 MB). The frame's GPU ms
and the passes', one run each:

| View | frame, probes at the hits | frame, the cache | `gi/trace` | age, rays, blend | entries at most |
|---|---|---|---|---|---|
| Bistro Exterior_1 | 6.883 | 6.884 | 2.012 → 1.566 | 0.014, 0.045, 0.059 | 53,664 |
| Bistro Exterior_2 | 5.903 | 6.001 | 1.485 → 1.209 | 0.008, 0.101, 0.038 | 55,081 |
| Bistro Exterior_1, clay | 6.087 | 5.990 | 1.631 → 1.254 | 0.011, 0.012, 0.067 | 45,272 |
| Village, the room | 7.822 | 7.826 | 1.188 → 0.937 | 0.008, 0.007, 0.005 | 25,701 |
| Village, the main street | 6.896 | 7.203 | 1.051 → 1.095 | 0.010, 0.006, 0.002 | 35,034 |
| Village, the landing | 7.072 | 6.833 | | | |

The probes still run for the pixels the bounce leaves (leaves, glass, the mirror rays) and for
the cache's newest entries; their budget under the cache is not revisited yet.

**NVIDIA's SHaRC under the bounce** (`r.gi.cache sharc`, off by default, D-088, 2026-10-30):
- **The passes**, on the main queue before `gi/trace`:
  - `gi/sharc clear`, only when the cache is turned on.
  - `gi/sharc update`: a path of up to 8 bounces from one pixel in each 5 × 5 block a frame,
    written into the hash grid of 2^20 slots (8 MB of keys, 16 MB of sums, 16 MB of resolved
    light).
  - `gi/sharc resolve`, four passes: the live slots, the resolve and their read-back for the
    overlay's count.
- **The cost:** the frame's GPU ms, the mean of three runs alternating with the probes; the
  passes' ms as the overlay times them:

| View | frame, probes at the hits | frame, SHaRC | `gi/trace` | update, resolve | slots at most |
|---|---|---|---|---|---|
| Bistro Exterior_1 | 7.184 | 8.475 | 2.084 → 2.737 | 0.161, 0.382 | 485,769 |
| Bistro Exterior_2 | 6.151 | 6.953 | 1.509 → 1.996 | 0.126, 0.318 | 536,069 |
| Village, the room | 8.165 | 8.387 | 1.274 → 1.234 | 0.110, 0.223 | 240,734 |
| Village, the main street | 7.131 | 7.553 | 1.082 → 1.385 | 0.040, 0.148 | 119,227 |
| Village, the landing | 7.068 | 7.121 | 1.067 → 0.895 | 0.080, 0.142 | 176,615 |

- **The overlay's resolve zone holds a wait.** Nsight's GPU Trace (`FORGE_ASYNC=0`, base clocks)
  times the dispatch at 0.04 ms and the update at 0.48–0.56 ms. NVIDIA's RTXGI 2.8.0 sample on
  its own Bistro at 1600 × 900, in the same trace: update 0.64–0.70 ms, resolve 0.08–0.09 ms
  over 4M slots.
- **Most of `gi/trace`'s growth at the Bistro** is SHaRC's rule for short segments: a hit nearer
  than its voxel's diagonal goes on along up to two more rays. The variants measured are in
  D-088.

**NVIDIA's NRC under the bounce** (`r.gi.cache nrc`, a trial, NVIDIA only, D-090, 2026-10-31):
- **The passes**, on the main queue:
  - `gi/nrc begin`: NRC's start of the frame, 0.003 ms.
  - `gi/nrc update`: NRC's training paths, 197 × 111 at 1600 × 900, up to 8 hits each, 0.004 ms.
  - `gi/trace`: the bounce, built from `nrc.slang`; its hits write NRC's queries.
  - `gi/nrc count`: the counts copied into NRC's counters.
  - `gi/nrc train`: NRC's inference at about 1.4 M queries and its training, its CUDA kernels in
    the frame's command buffer.
  - `gi/nrc resolve`: the answers added to the bounce's light, 0.05 ms.
- **The memory:** NRC's buffers take 125 MiB at 1600 × 900 and 171 MiB at 1080p. With its network
  and workspace the device-local heap grows by 267 MiB at 1080p.
- **The cost:** the frame's GPU ms, `tools/gi-compare.sh`, the mean of two 1,200-frame runs.
  The probes' and SHaRC's ran the same evening:

| View | probes | SHaRC | NRC | `gi/nrc train` |
|---|---|---|---|---|
| Chart | 3.32 | 3.40 | 4.37 | 1.14 |
| Cornell box | 2.99 | 3.10 | 4.25 | 1.27 |
| Classroom | 4.14 | 4.43 | 5.88 | 1.77 |
| Bedroom | 5.45 | 5.98 | 6.96 | 1.70 |
| Kitchen | 5.59 | 6.29 | 7.29 | 1.75 |
| Bistro Exterior_1 | 6.76 | 7.80 | 9.24 | 2.21 |
| Bistro Exterior_2 | 6.27 | 6.77 | 8.35 | 2.22 |
| Bistro at night | 21.41 | 26.88 | 24.54 | 2.28 |
| Village, the landing | 6.19 | 6.20 | 8.13 | 2.18 |
| Village, the room | 6.97 | 7.22 | 9.08 | 2.14 |
| Village, the main street | 6.73 | 7.11 | 7.98 | 1.15 |

- **What `gi/nrc train` follows:** NRC's inference grows with the queries, the bounce's hits.
  The chart and the street, much of their frame sky, take about 1.1 ms; full frames of hits take
  2.1–2.3 ms.
- **`gi/trace`** is the probes' cost, its counts kept in Forge's own buffer. Counted in NRC's,
  which lives where the host reads it back, the queries cost 1.4 ms more at the classroom
  (`nrc.slang`).

## A flat glowing piece's lamp as its rectangle (#369, #370, 2026-10-31)

`Emission::Flat` (D-087): a planar glowing piece's lamp is its rectangle, its diffuse light
Lambert's formula for a polygon clipped at each surface's horizon (`lamp_rect_share`), in the
resolve, the penumbra filter and every ray's hit (`lamp_weight`). Sphere and cone lamps run the
code they ran (0 px). Bitterli's rooms at night (`tools/gi-compare.sh`'s views, 1600 × 900,
1,200 frames, one run each), the frame's GPU ms before → after:

| View | probes | port | SHaRC | `gi/trace`, SHaRC |
|---|---|---|---|---|
| Cornell box (1 lamp) | 2.97 → 2.90 | 2.97 → 2.99 | 3.00 → 2.96 | 0.22 → 0.29 |
| Bedroom, clay (2 lamps) | 4.82 → 4.90 | 4.69 → 4.73 | 5.07 → 5.41 | 0.76 → 1.13 |
| Bedroom (2 lamps) | 5.03 → 5.18 | 4.93 → 5.06 | 5.35 → 5.73 | 0.76 → 1.13 |
| Kitchen, clay (4 lamps) | 4.89 → 5.12 | 4.73 → 4.95 | 5.14 → 5.72 | 0.80 → 1.31 |
| Kitchen (4 lamps) | 5.07 → 5.44 | 4.99 → 5.28 | 5.38 → 6.04 | 0.81 → 1.31 |

Most of it is `gi/trace`: each hit weighs every flat lamp of its place exactly, twice (the sum,
then the pick, `hit_lamps`), 0.1 to 0.2 ms a lamp at this size, the probes' bounce as SHaRC's.
To halve if the authored scenes grow many flat lamps: keep the weights of the first loop.

## The menu's frosted glass (#377, D-092, 2026-10-31)

Five passes, only while the game's menu shows (`app/menu glass *`), the village paused behind
the settings (`city-plan --village 600 --exec "app.menu graphics"`, 150 frames, the 5070 Ti):

| Look, window | copy | down (4 × 4) | blur x | blur y | glass | total |
|---|---|---|---|---|---|---|
| base, 1920 × 1080 | 0.019 | 0.010 | 0.006 | 0.005 | 0.011 | 0.051 ms |
| base, 3840 × 2160 | 0.044 | 0.025 | 0.012 | 0.011 | 0.039 | 0.131 ms |
| Carbon, 1920 × 1080 | 0.019 | 0.011 | 0.008 | 0.005 | 0.019 | 0.062 ms |
| Carbon, 3840 × 2160 | 0.050 | 0.028 | 0.015 | 0.011 | 0.070 | 0.174 ms |

The copy is a plain image copy of the frame; the blurs run at a quarter of its size in RGBA16F,
25 taps each. Carbon's glass pass (the default look, `app.menu_theme`) adds its glows, vignette
and dither per pixel. The menu's own quads (`app/hud`) cost 0.014 ms at 1080p, 0.042 ms at 4K
in either look.

## The galleries' upscaling modes (#377, D-092, 2026-10-31)

The village (`city-plan --village 600`) at 1920 × 1080, each mode switched at the console
(`--exec "r.aa dlss" --exec "r.dlss.mode quality"`), the GPU frame over 149 frames on the
5070 Ti. FSR is AMD's through its DLLs (D-082).

| Mode | Drawn at | GPU frame | Upscaler | `shading/standard` | meshlet pass 1 |
|---|---|---|---|---|---|
| DLAA | 1920 × 1080 | 6.44 ms | 0.56 | 0.84 | 1.37 |
| DLSS quality | 1280 × 720 | 4.69 ms | 0.60 | 0.38 | 1.13 |
| DLSS balanced | 1114 × 626 | 4.34 ms | 0.59 | 0.30 | 1.09 |
| DLSS performance | 960 × 540 | 4.03 ms | 0.59 | 0.22 | 1.04 |
| DLSS ultra performance | 640 × 360 | 3.55 ms | 0.54 | 0.10 | 0.94 |
| FSR native | 1920 × 1080 | 6.43 ms | 0.39 | 0.88 | 1.36 |
| FSR quality | 1280 × 720 | 4.48 ms | 0.33 | 0.39 | 1.14 |
| FSR performance | 960 × 540 | 3.74 ms | 0.27 | 0.22 | 1.04 |

The upscaler's own cost hardly moves with the mode; the shading follows the pixels. The geometry's
error counts the window's pixels, so the clusters stay as detailed as on screen and the meshlet
pass shrinks only with the raster's work (with the error in drawn pixels, ultra performance's
took 0.78 ms). The probes' rays (`gi/probe rays`) vary 0.9 to 1.6 ms between these runs, more
than the modes move them. The menu open over DLSS quality: 4.55 ms.

## An authored city district at 2560 × 1440 (D-094's first measure, D-083 step 4, 2026-11-01)

The private district of D-083's step 4 (a shipped city game's own data, ±256 m round one street,
drawn by a private city-blocks scenario; flat colours from its layered materials, D-095 not built):
262,017 instances of 6,959 meshes within 256 m, 7.1 M unique and 156.5 M instanced triangles, 5.5 M
clusters, everything resident (`Residency::All`). By day (the scenario's afternoon sun), the street's
end, `--width 2560 --height 1440`, 600 frames:

| | DLAA | DLSS Quality |
|---|---|---|
| GPU frame | 10.6 ms (p99 12.7) | 6.8 ms (p99 9.7) |
| `gi/trace` | 2.8 | 1.3 |
| `gi/probe rays` + `blend` | 1.9 | 1.9 |
| REBLUR (six passes) | 1.1 | |
| `shading/standard` | 1.5 | 0.7 |
| `temporal/DLSS` | 0.8 | 0.8 |
| `shadow/trace` | 0.7 | 0.3 |

In motion under DLSS Quality (`--fixed-step`, 900 frames; the first frame ~100 ms each run): turning
120°/s p50 6.8 / p99 8.0 ms, driving 25 m/s 5.7 / 9.2, flying at 40 m/s over the roofs into the
street 5.8 / 8.7. VRAM 3.9 GB (2.3 GB geometry: #387, pages about a tenth full). Loading: the cook
19.8 s cold on all cores (a 196 MB mesh cache), the scene 2.5 s, the BLAS 0.7 s; 16–20 s a warm run.

- **Within D-094's 8.33 ms under DLSS Quality by day,** the global illumination half the frame. Not
  under DLAA (10.6 ms).
- **Streamed by cell** (D-096's first step): 7.0 ms against 6.65, the loading screen 1.2 s against
  2.8; no memory saved yet (D-096). In real time (one edit a frame, a 256 MiB pool, instance
  occlusion on), flying at 40 m/s: p50 5.79 / p99 7.65 ms since an edit's instance records copy
  as runs, not one region each (p99 13.7–14.0 before: `scene/edit` 3–19 ms on the frames that
  published a loaded cell).
- **At night with its 11,150 lights as lamps** (6,640 within 256 m): 43.4 ms with the light lists
  (`shading/standard` 9.9, `shadow/lamp rays` 9.6, `gi/probe rays` 9.5, `gi/trace` 8.6), 28.0 ms
  with ReSTIR DI (`--lamp-restir`: the shading 0.7 + `shadow/lamp restir` 2.9), the GI rays' hits
  still weighing every lamp in reach (#386). With those hits sampling their lamps past 32 in reach
  (16 drawn, one kept by weight, the same night): **13.7 ms** (`gi/trace` 8.6 → 2.3, `gi/probe rays`
  9.4 → 1.8, `shading/reflections` 1.4 weighing every lamp as before). The Bistro's night against
  Forge's path: the probes 0.097 → 0.096, the frame's light ×1.005 both: the same light. Its
  shimmer, a still camera under DLAA (pixels moving over 2 codes between frames ten apart): 0.587
  and 0.470 % before, 0.582 and 0.467 % after; its frame 21.8 → 18.8 ms.
- **Packed pages** (#387): resident, VRAM 3.64 → 2.38 GB; streamed, 1,932 of the 1 GiB pool's 8,192
  pages resident (it was full), so a 256 MiB pool holds the view.
- **Its turning meshes as movers** (fans, turning signs: 549 within 256 m, each with its own
  material rows, `MeshletSceneBuilder::set_instance_material`): the street by day at 1600 × 900,
  1,200 frames, two runs each, 5.22 → 5.35 ms (+0.13). Their structure's build (`movers/tlas`)
  shows 0.38 ms, more than 549 records take: its zone counts the wait on the work before it. At
  night (ReSTIR DI, DLSS Quality at 2560 × 1440): 14.02 → 14.48 ms, every ray also walking the
  movers' structure (`shadow/lamp restir` +0.19, `gi/trace` +0.2). Not their build: refitted
  (`FORGE_TLAS_REFIT=1`) `movers/tlas` shows 0.03 ms and the frame is the same; nor their hits:
  drawn but seen by no ray, 14.46 against 14.41. Since the rays skip the movers' structure when
  no mover is met by them (`Frame::movers_rays`), the district traces its turning meshes at rest (a
  static copy no pass draws) and draws them turning (movers no ray meets): 14.18 ms against 14.45
  (two runs each), `shadow/lamp restir` back to its 2.79 without them; 14.01 with none.
- **Its layered materials** (D-095, built 2026-11-01), along the shipped game's benchmark path in
  the private district's second square (DLSS Quality, 16:21, 1,591 lamps): flat colours 12.88 ms →
  layered 14.06 ms; `shading/standard` 0.79 → 1.63 ms (979 setups, usually two to four layers
  weighed a pixel); 831 maps, 262 MB in the game's own block formats.
- **The night's lamps without most shadows** (D-065's amendment, #386): only the lights the source's
  raster mode shadows (465 of 6,640), 14.6 → 14.0 ms; the shadow rays are a small part of the night.
- **The mirror rays' hits weigh their column's lamps** (#386, 2026-11-04): the frame's lamps of
  every region in a grid of 32 × 32 columns of 8 m round the camera (`lamps::NearLamps`, rebuilt
  with the frame's set, up to 1 MiB a frame slot), each column listing those whose reach meets it.
  A mirror ray's hit weighs every lamp exactly, twice; now those of its column alone, the same sums
  and picks (0 px at the owner's bar view, with and without DLSS). The benchmark path by day
  (DLSS Quality at 2560 × 1440, 5,000 frames, `--lamp-restir`): `shading/reflections` 0.665 →
  0.492 ms, the frame 17.42 → 17.27 (p99 20.29 → 19.57); the bar at 1920 × 1080 without the
  upscaler 2.02 → 1.40 ms. The sampled hits (the bounce's, the probes') and ReSTIR's candidates
  drawn from the column too came to more shadow rays, not less time (each about +0.1 ms on the
  path, the still camera's shimmer 1.24 → 1.17 % in the bar, 2.49 → 2.74 % in the street at night):
  left as they were. With the lamps off the path takes 8.63 ms: the lamps cost 8.8 of its 17.4
  (`shadow/lamp restir` 4.65 and its REBLUR about 1.1, the bounce's hits 1.3, the probes' 1.05).
- **ReSTIR's candidates from the column** (#386, 2026-11-04): the pixels' lamp places take the grid's
  column too (the light lists' loops the same: 0 px at the Bistro's night), and ReSTIR DI draws
  4 candidates where they come from a column (`RestirSettings::column_candidates`), lamps whose
  reach meets the pixel's 8 m column, in place of 16 over the frame's every lamp. The benchmark path, alternating two
  runs each: the frame 16.06 / 15.99 → 15.43 / 15.36 ms, `shadow/lamp restir` 4.28 → 3.52, p99
  19.1 → 18.5. A still camera's shimmer (pixels moving over 2 codes between frames ten apart, the
  frames repeat to the pixel): the district's bar 1.235 → 1.202 %, its street at night 2.492 →
  2.464 %, the Bistro's night (ReSTIR) 1.769 → 1.747 % for 4.62 → 3.96 ms; the light within 0.2 %.
  Measured beside it and left: 8 of the column's (more shimmer: 2.587 % in the street, 1.847 % in
  the Bistro), 8 of every lamp's (1.294 % in the bar), one spatial sample (−0.8 ms, the bar 1.545 %),
  and RTXDI's pairwise bias correction (−0.3 to −0.8 ms, but the Bistro's night 17 % darker: its
  lamps round walls, #372).
- **The lamps' fog** (D-099 step 1, 2026-11-04): 25 fog boxes in reach, the lamps unshadowed: the
  bar at the benchmark's 20 s `fog/light` 0.56 ms (its first, jittered form), the bathroom 0.30
  with the froxels lit at their middles; `fog/apply` 0.06–0.07, `fog/integrate` 0.001.
- **The probes' light in the fog** (D-099 item 3, 2026-11-04): two probe lookups a froxel where its
  share of that light counts. `fog/light` at 1600 × 900 (the froxels are fixed, 160 × 90 × 64):
  the bar by day 1.89 → 2.41 ms, at night 3.03 → 3.62, the street by day 1.34 → 1.77 as first
  pushed; with the extinction blended with its share and the lookup in its own branch, the bar
  2.12 by day and 3.30 at night. `--fog-ambient 0` for the A/B.
- **What else the path's gap could take** (the owner's choice; one run each, the same session):
  D-097's baked probe rays (`FORGE_GI_BAKED=1`) 17.27 → 16.40 ms (`gi/probe rays` 2.75 → 2.02;
  0.01 more error against the path tracer by D-097's measure); the per-pixel bounce off
  (`r.gi.trace=0`) 14.18 ms, both 13.21 (the bounce brings the error from 0.043 to 0.034).
- **The district's path after the source's light radii** (2026-11-04 night, `Lamp::range`, the fog
  with the probes' light): DLSS Quality 13.74–14.38 ms (two runs). At DLSS Balanced, D-094's wish:
  12.49 ms (p50 12.59, p99 13.59); with D-097's baked probe rays 11.72; with the per-pixel bounce
  off too 10.03 (p99 10.98), against the source's own 9.26 ms (108 fps, RT Ultra, Balanced). The
  passes at Balanced: `gi/probe rays` 2.31, `shadow/lamp restir` 2.09, `gi/trace` 1.54,
  `gi/probe blend` 0.70.
- **The steam** (D-064's `steam-column` and `steam-vent`, 2026-11-05): the source's steam emitters
  within 60 m of the camera. Measured on the path by day (DLSS Quality, 5,000 frames), with and
  without steam, one run each, back to back:
  - **Cost:** the frame goes from 14.353 to 14.625 ms, and `particles/draw` takes 0.238 ms. The
    puffs are fill-bound: wide, faint and overlapping.
  - **The same puffs from the baked flipbook:** 14.652 ms (p99 16.87 → 17.18), `particles/draw`
    0.351 ms (four reads a pixel). They also drew a coil of lit rims.
  - **First tuning:** fewer, denser and smaller puffs drew in 0.187 ms, but read as balls.
  - **Earlier forms:** denser ones, or ones emitted over the whole district, cost up to +1.24 ms.
- **The fog's history, the steam's layer under DLSS** (D-099's and D-064's amendments,
  2026-11-05; the path by day, 2560 × 1440, DLSS Quality, 5,000 frames; interleaved runs after a
  warm-up, the first run of a batch reading about 0.3 ms slower):
  - **The particles' layer** against the old order: 15.82 and 16.07 ms against 15.80 and 15.77
    (p99 17.80–18.10 against 17.75–17.86); `particles/composite` 0.04 ms, `particles/draw` 0.23 as
    before. The puffs' sun, five shadow rays and up to four short ones each (D-064's amendment):
    `particles/advance` 0.001 ms with about 1,500 particles alive.
  - **The steam's narrower columns** (puffs up to 1.8 m, not 3.2; six a second, not four):
    `particles/draw` 0.23 → 0.135 ms, 1,867 particles alive at most; the frame 15.79 ms (p99
    17.70), one run after a warm-up.
  - **The fog's history:** `fog/light` 0.43 → 0.46–0.47 ms (its zone, beside the particles'
    draw). The frame stays within the runs' spread: 14.80 and 15.73 ms without, 15.62 and 15.95 ms
    with (one run without had the lamps' ReSTIR 0.3 ms faster too).
  - **Left out:** the particles drawn after DLSS at the window's size (16.57 and 17.17 ms against
    16.13 and 16.12, p99 20.0–20.3), and `fog/light` on the async queue (16.47 ms).
  - **The fog's cull** (`FogParams::cull`, D-099's amendment): `fog/tiles` 0.002 ms and
    `fog/bound` 0.001 ms, zones that may overlap other work. The bar's clip at 1280 × 720 7.52 →
    7.18 ms, the street's 7.72 → 7.51. On the path at 2560 × 1440, `fog/light`'s zone 0.49 →
    0.37; the frame's gain is inside the runs' spread (ReSTIR alone moved 0.26 ms).
  - **`fog/light`'s zone** reads 0.47–0.50 ms beside the particles' draw, which runs at the same
    time with no barrier between them; with no particle alive it reads 0.91 ms (the street at
    1280 × 720). The zones quoted above for it (0.45–0.56 ms) are short in the same way.
- **The distance fog** (D-101, 2026-11-05; the same path and runs, the private district reading its
  source's distant fog: two layers from 200 m, on surfaces and the sky up to 8°): `fog/apply`
  0.072 and 0.086 ms without, 0.086 and 0.092 with, about +0.01 ms (two exponential integrals, a
  phase and two sky lookups a pixel in the pass that was there). The frame 15.65 and 15.70 ms
  without, 16.00 and 15.71 with: within the runs' spread (the 16.00 run's probe rays read 0.7 ms
  slow on their own). The aerosols (`Look::aerosols`) change the atmosphere's tables, not their
  cost.
- **The puddles' mirror rays** (#395, 2026-11-05; the same path and runs, `r.reflections.decals`
  0 against 1):
  - **Every pixel its decals smoothed traced:** the frame 15.63 and 15.74 ms → 16.28 and 16.49
    (`gi/probe rays` +0.28, the rays contending on the async queue; `shading/standard` +0.16,
    `shading/reflections` +0.14). The district's glossy paint decals (logos, graffiti, roughness
    0.3 to 0.4) took rays for a few percent of their reflection.
  - **From half its reflection** (`DECAL_MIRROR_LEAST`, faded in to 0.8; kept): 15.67 and 15.81 ms
    without, 15.71 and 15.86 with; `shading/reflections` 0.220 and 0.240 → 0.260 and 0.263,
    `shading/standard` +0.03. Only scenes whose decals lay a roughness map run either.
  - **Filling the relief under them** (`decal_fill`, 2026-11-06): no pass of its own, and not timed
    alone; a few instructions per pixel, a normalize where a decal lies.
- **Flat lamps weighed cheaply at the rays' hits** (#396, 2026-11-05; the same path, the private
  district's tubes of 4 m or more as flat pieces against as points): exact weights at every hit cost
  +0.3 ms whatever the tubes' number (the polygon integral for each lamp weighed); the cheap weights
  from the rectangle's nearest point, the exact light for the picked one alone: points 15.46, 15.63
  and 15.72 ms, flat pieces 15.69, 15.80 and 15.88 (+0.19; `gi/probe rays` and `gi/trace` +0.06 to
  +0.2, noisy).
- **Tubes** (#396, 2026-11-05; the same path, interleaved after a warm-up, the evening's runs
  ±0.3 to 0.5 ms apart): the private district's two-sided strips of a metre or more as one tube
  each (`Emission::Tube`), against their flat pieces (from 4 m) and points.
  - **Kept, its range from its line (`lamp_tube_window`):** 16.30 and 15.74 ms; flat pieces 16.10
    and 15.56; points 15.88 and 15.30. `shadow/lamp restir` 3.26 and 3.11 against 3.10 and 2.96
    (flat pieces) and 3.17 and 3.08 (points).
  - **Its range a sphere about its middle** (1cc2f749, since corrected): 16.99 and 16.80 ms, flat
    pieces 16.90 and 16.71 in that batch (+0.09 over them, where the kept form is +0.2); it left long
    strips with short ranges dark beyond 1 to 3 m of their middles.
  - **A sphere of its range plus its half length:** 17.63 and 17.05 ms in that batch,
    `shadow/lamp restir` 3.45 and 3.32: the light reached well past the capsule beside the strip.
  - **Not quite like for like:** one-sided strips of 4 m or more stay flat pieces in that viewer, their
    ranges still spheres about their middles, so the flat pieces' runs light less.
  - **The tubes' number** does not count: from 4 m and from 1 m, 17.30 and 17.35 ms on average
    over two pairs each (before the review's fixes, their ranges past their ends).

## Instances scaled per axis: the 96-byte record (#380, 2026-11-01)

`Instance` grew from 80 to 96 bytes (`stretch`, each axis's share of the scale). `tools/timings.sh`,
the build before (1ea8b42c) against it, three runs each, medians (ms): city 5.226 → 5.231, its orbit
5.194 → 5.231, its flight 4.544 → 4.574, resident 5.155 → 5.144, meshlets 0.299 → 0.299, its orbit
0.177 → 0.177, side at 700 1.589 → 1.617, the ballad at 900p 2.187 → 2.199 and 1440p 3.760 → 3.773.
At most +0.04 ms (the orbit's first cluster cull, which reads every instance's record: 0.564 →
0.611), +1–2 % at most, under 1 % in most views. If it ever weighs, the stretch fits the 80 bytes
as three half floats.

**The village's plants per axis (2026-12-09, #380).** The plants, their proxies and their impostors
take their scale per axis; a stretched instance keeps the cone cull (tested in its object's frame).
The village at 600 m, 15:00, RTX 5060 Laptop at 2000 × 1125, the build before (bc836840) against it,
both under FSR, three alternating runs each, medians (ms): from the air 22.65 → 23.44, the main
street 24.89 → 26.01, the green 25.99 → 26.30 (within the runs' spread). What grows is the probes'
rays (+0.2 to +0.7) and the first meshlet pass (+0.2 to +0.55): taller crowns where the plan wanted
them, and the plants' spheres and cut errors taken on their largest axis, so their ladder steps a
little further out. The cone cull in the object's frame won back little (from the air +1.1 → +0.8).

## The village's surroundings (D-113, #434, 2026-12-09)

The ground and the water past the village's plan (step 1): 576 tiles, 521,000 triangles, made in
0.14 s. RTX 5060 Laptop, 2000 × 1125, DLSS, 15:00, without (`--no-surround`) and with, three
alternating runs each, medians (ms): from the air 27.14 → 29.44 (`shading/standard` 5.64 → 7.24,
`gi/probe rays` 5.54 → 6.09, `shadow/trace` 0.89 → 1.16), the main street 30.26 → 30.76, the green
28.32 → 28.68. A third of the start view's pixels are ground where they were sky. Two levers taken:
the probes' rays meet the tiles within a kilometre of the plan alone (0.27 ms of probe rays), and
past 150 m the grass is drawn without its stochastic tiling (0.27 ms of shading with it on every
tile). The load: 2.7 → 2.9 s warm.

**The woods** (step 2, the same day): the ground raised by a canopy in its own row, no more
geometry. From the air, without the surroundings and with: 26.78 → 29.73 ms, about 0.3 ms over the
ground alone (`shading/standard` 7.24 → 7.42: the canopy's stochastic tiling).

**The haze** (step 3, 2026-12-10): D-101's distance fog, `fog/apply` 0.19 ms; its froxels' passes no
longer run for a distance fog alone (`fog/light` was 0.31 ms for an empty volume). The three steps
together, without the surroundings and with: from the air 26.71 → 29.72 ms, the main street 30.39
→ 31.60, the green 28.37 → 29.01.

**Timed again by day (2026-12-11)**, with the trees on the woods' slopes, the woods' edge cut along
its contour (541,000 triangles) and the tiles ground to the rays; four alternating runs each,
medians (ms), without and with:

| | From the air | The main street, 28 m from the north edge | The green |
|---|---|---|---|
| The frame | 26.70 → 29.55 | 29.90 → 31.78 | 29.25 → 30.15 |
| `shading/standard` | 5.54 → 7.13 | 7.90 → 8.06 | 8.62 → 8.60 |
| `gi/probe rays` | 5.51 → 5.94 | 10.06 → 10.78 | 7.57 → 7.93 |
| `gi/probe blend` | 0.55 → 0.73 | 1.85 → 2.08 | 1.64 → 1.71 |
| `shadow/trace` | 0.87 → 1.14 | 1.88 → 2.06 | 1.16 → 1.24 |
| `geometry/meshlet pass 1` | 7.89 → 7.98 | 4.02 → 4.47 | the same |
| `impostors/draw` | 1.40 → 1.60 | 0.62 → 0.67 | the same |
| `fog/apply` | 0.19 | 0.19 | 0.15 |

The green's frames moved by ±1 ms between runs that evening (the machine in use); the air's and
the main street's within 0.2. The main street's rise over the three steps' 1.2 ms is the trees on
the woods' slopes, which stand in its view.

**What the far ground's shading is made of** (the air view, the surroundings' 1.71 ms of
`shading/standard` before the change below; an early path for the ground past 450 m tried in the
resolve, then taken out): 0.69 ms to rebuild the pixels from the visibility buffer and light them
by the sun, its shadow, the clouds, the sky and the occlusion alone; 0.41 ms of texture lookups;
0.61 ms for everything else a standard row does (the probes, the sky's reflection, the
micro-shadows, the lamps, the decals). A shading class of its own for the far ground would save
0.9 ms at most from the air: not built (D-113). Taken: the far fields' rows without the grass's
normal map, averaged flat by its mips at that distance (1.71 → 1.59 ms; 29 pixels of the air view
change). Tried without gain: the probes' rays meeting the tiles to 400 m, or not at all (the probe
passes' time moves by 0.3 ms from run to run, more than either changed it).

## A start after a shader's change (#348, 2026-12-12)

The owner: "the loadings seem to be too long compared to what it loads; more than 72 seconds for
one of the demos". The village starts in 3 to 4 s with its shaders in the caches (the compiler's,
by source, and the driver's, by compiled code). After a change of `meshlet.slang`'s compiled code
both miss, and the same start took **136 to 155 s** (RTX 5060 Laptop): every demo's next start
pays it once, as it did all through an evening of shader edits in the checkout the owner starts
from. Where it went, from a start's log:

- the compiler, the entries side by side: about 33 s, the four shading entries 21 to 23 s each;
- the driver, the four shading pipelines side by side: 28 to 38 s each, 41 s in all;
- **the same again for the impostors' bake**, its renderer a second copy of the shading passes
  (`meshlet_bake.slang`), made before the baker knew whether any impostor was missing from the
  cache: about 60 s, with the village's 81 kinds all cached and nothing baked.

**The baker's tools made only for a bake** (`ImpostorBaker::new`: where a source is not in the
derived cache, under the loading screen; else never): the same cold start **68 to 70 s**. A start
that does bake pays as before.

Tried, not kept: a shading pipeline only for the classes a scene's material table has, the
standard class's with the renderer and the others once the scene is known. 88 s: two waits in a
row where the four together take one, and the village's table holds stock ice and jelly rows no
instance draws. The driver does make pipelines side by side; each is slow while the compiler has
every core. Each shading pipeline's two parts are now logged when either takes half a second
("a shading pipeline made": `compile_ms`, `driver_ms`).

**The city's own 34 s, with every shader cached** (the same day): the rays' structures took 31 s
of its start for 1.4 M traced triangles (`blas_ms`), where the village's 2.2 M take half a
second. Splitting each cut's cut-out sections from the rest (#307), the builder read every
instance's mesh's sections whole to count its rows: a million rocks, 40,000 sections each. Each
cut's rows are now counted once. Starts, RTX 5060 Laptop, shaders cached: the city (every page
resident) 33.8 → 3.1 s (`blas_ms` 31,348 → 112), streamed 4.1 s; the island 14.7 → 3.8 s (6,074 →
635). The images: 0 pixels (the asteroids, the island, the materials lab, the city, the village).
A start after a change to the renderer's code still bakes the scene's impostors again (their
cache's key holds a digest of `meshlet.rs` and the shaders: the village's 81 kinds, 30 to 40 s
once).

## The crowns as volumes of leaves for the far shadows (D-114 step 1, #381, 2026-12-11)

Past 60 m the sun's shadow rays met each plant's opaque shadow proxy; they now meet its wood and
its crown as 8 spheres of leaves at most, in a top-level structure of the crowns' own traced
after the scene's, each sphere taken at random by the ray's chord through it. RTX 5060 Laptop,
2000 × 1125, DLAA, 18:00, the proxies (`--crown-proxies`) against the volumes, three alternating
runs each, medians (ms):

| | The wood from above (every pixel past 60 m) | From the air | The main street | The green |
|---|---|---|---|---|
| The frame | 27.01 → 27.75 | 29.82 → 29.97 | 32.24 → 32.51 | 29.36 → 29.40 |
| `shadow/trace` | 1.27 → 1.72 | 1.14 → 1.59 | 2.07 → 2.13 | 1.25 → 1.32 |

The cards' shadows everywhere (`--far-shadows 0`) cost 1.98 ms of `shadow/trace` on the wood.
What was tried on the way: every lump its own sphere (9,784 spheres in place of 461),
`shadow/trace` 5.6 ms on the approach; from 2 to 8 spheres a crown, the same cost; the crowns in
the scene's own structure, the same frame; the impostors' sun rays through the crowns too,
`impostors/draw` 1.74 → 2.61 ms from the air for no pop less, so they keep the opaque stand-ins.
The rays hold 90,000 triangles more (the plants' wood alone, 2,154,457 → 2,244,342).

## The village with its leaves as shoots (`--twig-leaves`, D-091, #379, 2026-12-12)

What the prototype costs today, before anything of D-115 is built. RTX 5060 Laptop, 2000 × 1125,
DLAA, 18:00, the lumps against the shoots, three alternating runs each, medians (ms). The
frame's time is the first round's, taken with the machine otherwise idle: a second session's
work on the CPU stretched the later rounds' frames by up to 10 ms, their passes unchanged.
Measured on b6b2a400, before the micromaps' fix above.

| | From the air | The main street | The green | The wood's edge (`-40,1.7,178,139.1,12`) | The wood from above (`-40,60,178,139.1,-50`) |
|---|---|---|---|---|---|
| The frame | 30.1 → 45.1 | 32.7 → 48.2 | 30.3 → 37.4 | 33.6 → 51.8 | 30.7 → 48.0 |
| Triangles drawn (M) | 8.8 → 44.3 | 4.4 → 27.8 | 2.5 → 12.4 | 2.2 → 22.7 | 3.4 → 27.5 |
| The geometry's passes | 9.6 → 23.0 | 6.0 → 17.2 | 4.3 → 10.0 | 5.0 → 14.8 | 6.4 → 16.9 |
| of them `meshlet pass 1` | 8.2 → 20.0 | 4.6 → 13.2 | 2.9 → 6.2 | 4.0 → 11.5 | 5.4 → 14.9 |
| and `cluster cull 1` | 0.9 → 2.1 | 0.7 → 1.9 | 0.9 → 2.2 | 0.6 → 1.5 | 0.5 → 1.4 |
| `gi/probe rays` | 6.1 → 6.5 | 10.5 → 13.5 | 8.2 → 8.6 | 10.4 → 17.5 | 9.2 → 11.5 |
| `shadow/trace` | 1.64 → 1.78 | 2.15 → 3.63 | 1.33 → 1.70 | 2.29 → 4.12 | 2.21 → 3.57 |
| The shadows' passes (their denoiser's three filters with it) | 4.8 → 5.1 | 5.2 → 8.0 | 5.1 → 5.5 | 5.0 → 10.4 | 7.4 → 9.7 |
| `shading/standard` | 7.4 → 8.1 | 8.5 → 9.7 | 9.3 → 9.8 | 10.8 → 11.4 | 9.1 → 13.1 |

- **Where it goes:** the geometry first, 5.6 to 13.4 ms: five to ten times the triangles, every
  shoot drawn out to where its tree's lumps stand 9 px across: a tree's sphere 49 to 59 px, a
  grown holm oak 340 m off, where one of its shoots' cards is three quarters of a pixel (a
  lump's card is 2 to 3 px there).
  Then the probes' rays (0.3 to 7.1 ms: their hits' sun rays through the shoots), the shadows
  (0.3 to 5.3 ms: the trace, and a denoiser that filters more of the screen under dappled shade)
  and the shading (0.5 to 4.0 ms).
- **What the scene holds:** 381.9 M triangles placed where the lumps' village has 108.6 M, 19.4 M
  clusters for 7.8 M, 952 MiB of geometry for 555, the rays' structures 4.59 M triangles and 347
  MiB for 2.24 M and 175; VRAM 2.19 GiB for 1.84. A grown holm oak is 228,848 triangles (42,750
  shoots of four, its wood and twigs 57,800), a lime 210,154, an olive 60,098, a plane 68,587, an
  Aleppo pine 44,227, the shrubs 300 to 14,000.
- **With the micromaps' fix** (above): `shadow/trace` 3.47 at the wood's edge and 2.90 on the main
  street, a start 5 to 6 s where it took 13 to 19.
- **With D-115's step 1** (2026-12-12: a crown of shoots' volume without cores at 0.55 of its
  density, smaller proxies for the probes): `shadow/trace` 3.59 → 4.18 ms on the wood from above
  and 1.87 → 2.04 from the air, a far ray going further before a leaf takes it (the shoots' own
  shadows everywhere 4.91 and 2.41); `gi/probe rays` as before.
- **With D-115's step 2** (2026-12-12: no shells, the shoots straight into their impostor, its
  sun through the crowns' volumes), two alternating runs each: from the air the frame 44.4 →
  39.4 ms, the geometry's passes 22.4 → 15.9 (44.3 → 36.0 M triangles), `impostors/draw` 1.61 →
  3.75 (1.87 with the stand-ins' rays: the crowns' volumes cost 1.9); the main street 47.7 →
  46.6, the geometry 16.9 → 15.0, `impostors/draw` 0.85 → 1.89.
- **Where the shoots' crossing stands** (D-115 step 3, measured, not built; `--tree-ladder PX`,
  two alternating runs each; the frame and the geometry's passes): from the air 39.2 and 15.9 ms
  at 9 px (the default), 32.1 and 8.9 at 11, 29.8 and 6.7 at 13, 25.9 and 3.5 at 18, the lumps'
  village 30.5 and 9.6; on the main street 46.7 and 15.0, 43.1 and 11.7, 41.6 and 10.0, 38.9 and
  7.4, the lumps 32.4 and 5.9. Frames of 128 texels: 243 MiB more for the same picture.
- **A still camera's shimmer and the jitter** (D-116, #440; no cost in time). The share of the
  main street's pixels changing by more than 2 levels, the mean over a jitter cycle's pairs: the
  shoots 1.96 % at Halton's eight positions and 0.89 % at the rotated grid's four (the default
  since 2026-12-12), the lumps 0.29 and 0.14 %; turning 2 px a frame the same at both (the
  shoots 2.7 to 2.9 %, the lumps 1.2 to 1.3 %). The still-camera figures quoted in this file
  before that day were taken at eight positions, frames ten apart.
- **The shoots' cut-outs fuller far off** (D-116, `r.cutouts.fuller`): the still shimmer 0.89 →
  0.60 % of the main street, turning 2.7–2.8 → 1.8–1.9 %. No cost: the geometry's first pass
  13.2 → 13.1 ms from the air, 8.3 → 6.5 at the junction (`--view=21.6,12,-36.5,-0.0,-30`),
  5.6 → 5.2 on the green, one run each (fuller leaves hide more behind them).
- **The options for its far steps and their costs:** D-115.

## Small meshes' pages shared (#387, 2026-11-01)

The scene builder packs every mesh whose pages hold at most 64 KiB together (up to eight pages)
into shared pages, always resident (`pack_small_meshes`, static scenes; `FORGE_NO_PAGE_PACKING=1`
for the A/B). The private district (D-083 step 4) resident, the street, 2560 × 1440 under DLSS
Quality: 6,048 of its 6,959 meshes packed, its pages 12,539 → 2,436 (768 shared), geometry 2,337 →
1,074 MB, VRAM 3.64 → 2.38 GB; the frame 6.66 → 6.62 ms. A first rule (one page each, half full at
most) took 1,225 meshes and 151 MB: most props span two or three thin pages.

**In a streamed scene's edits too (2026-11-11, D-106).** A mesh an edit brings shares pages the same way (`SceneEditor::add_mesh`), first fit, the page leaving with its
last mesh. The private district flown in real time, 6,200 frames, 2560 × 1440 under DLSS Quality: 16,300 meshes held, 1,776 shared pages 95 % full; the pool's 16,384
pages all taken → 10,200; 12 to 29 pages uploaded a frame → 0 to 1; up to 1,100 wanted pages absent → 31 at most; up to 768 pieces refused in one update → none. The
frame: p50 10.4 → 10.2 ms, p99 14.4 → 13.9. With a 1,536 MiB pool: the same, and VRAM 88.9 → 85.5 %.

## What the rays hold of a streamed scene (D-106, 2026-11-11)

The private district flown in real time, 6,200 frames, 2560 × 1440 under DLSS Quality. The rays' room sized by each mesh's cut
(`MeshRays::cut_size`) in place of every level of detail: the hit data 1,865 → 1,184 MiB, geometry 6,586 → 5,851 MiB, VRAM 83.8 → 78.4 %,
the picture untouched. The cuts within 1 cm of the meshes as drawn (`MeshRays::error`): the rays' triangles 25.5 → 20.3 M at most, the hit
data 994 MiB, geometry 5,372 MiB, VRAM 75.6 %; `gi/trace` 1.63 → 1.59 ms, the probes' rays 1.31 → 1.28 ms; p50 10.0 ms, p99 13.5.

## Moving materials (D-104, #398, 2026-11-07)

No pass of its own. Each frame the CPU writes the moving rows, 240 bytes each, into the frame slot's
table, and the hologram pass's moving rows, 64 bytes each, into its slot's rows.
- **The private district on its benchmark path,** 2560 × 1440 under DLSS Quality: 578 rows and 13 hologram pictures move.
- **The frame:** no clear cost. Moving, 17.79, 19.07 and 18.08 ms; still, 18.27 and 17.68 ms. The 19.07 ms run was slow in its probes.
- **VRAM:** +193 MiB, one more copy of the 800,000-row table (the table as built serves frame slot 0). Two copies, as first pushed, cost +386 MiB.
- **Slideshows** (`set_material_slides`): the private district's 299 advert boards ride in the same tables, so the only cost is their rows written each frame.

## A district's layered masks made on workers (#214, 2026-11-07)

The private district loads 2,424 layered materials' setups. Each setup's masks were read in parallel, then
packed four to a texture, given their levels and uploaded one texture at a time on the main thread. Now
`forge_render::material::layer_mask_textures` makes the textures on the loader's workers, and
`TextureSet::add_all` uploads them together (16 MiB a submission, `upload_textures`):

- **The setups:** 7.39 s → 3.64 s (the parallel read 2.45 → 2.28 s, now with the textures made in it; the upload 4.57 → 1.34 s).
- **The district's loading screen:** 17.6 s → 13.2 and 14.7 s over two runs.
- **The picture:** two of its stills differ from its baseline's by 109 and 299 pixels (FLIP mean 0.0007, 0.0004). The same build differs from itself by 97 and 350, so the change is within run-to-run noise.

**Then the presence maps together too** (`TextureSet::add_presences`, the same day). Each setup's presence map went up
in its own submission, waited on: 2,424 waits. Now they go up as the masks do, 16 MiB a submission. The upload after
the masks took about 0.35 s; it now takes 0.045 s.

**The district's streamed start through the day,** its loading screen, warm (the files in the system's cache), from its
package:

| Step | Before | After |
|---|---|---|
| The layered setups' masks, stored as made (D-053 step 5) | 2.6 s made | 0.7 s read |
| Their presence maps together | 0.35 s | 0.045 s |
| The neon signs' 144 gradient maps baked on all cores (the district's viewer) | 1.3 s | 0.22 s |
| **The loading screen** | **7.3 s** (12.2 s on a colder start the same day) | **4.3 and 4.4 s** |

**Then the textures' alpha on all cores.** What the CPU knows of each texture's alpha (for the rays' opacity
micromaps, #333) was found one texture after another as each was added: the 7,700 block-compressed maps' alpha planes
decoded, the 5,000 mask textures' alpha scanned. A probe of the upload showed where the time went:

- **The maps:** the GPU's part (allocating, writing the staging, the copies and their wait) was 0.32 s of the maps'
  0.65 s. The decoding took the rest.
- **The masks:** the GPU's part was 0.46 s of 0.95 s. Scanning their 3.4 GiB took the rest.

`TextureSet::add_all` and the new `add_all_compressed` now find the alphas on all cores (`par_chunks_mut`), the same
alphas as one at a time (a GPU test). The maps' upload went 0.65 → 0.44 s and the masks' 0.95 → 0.82 s. The loading
screen is now 4.0 to 4.15 s over three runs.

What is left: those uploads, the masks' reading as made (0.7 s), the maps' reading (0.2 s warm) and the scene's build.
The device and DLSS's start (about 4.7 s, NGX) come before the loading screen. The stills stay within the runs' noise.

## A streamed district's meshes with its cells (#338, D-096, 2026-11-07)

The private district streamed along its path in real time (one edit a frame), at 2560 × 1440 under DLSS Quality, two
alternated runs each:

| | Every mesh registered at the start | Meshes with the cells that use them (`SharedMeshes`) |
|---|---|---|
| Frame | 15.45, 15.24 ms | 14.39, 14.38 ms |
| p50 | 15.85, 15.66 ms | 14.91, 14.88 ms |
| p99 | 18.66, 18.62 ms | 17.48, 17.50 ms |
| Geometry | 5,397 MiB | 4,395 MiB |
| VRAM | 12.8 GB | 11.8 GB |

Both were measured before the cut-out fix of the same day, so neither run drew the cut-outs' raster. With it, the
meshes with their cells gave 15.81 and 15.94 ms a frame, p99 18.67 and 18.75 ms (the second read from a package, D-053
step 5), geometry the same.

## The textures' feedback (#385, 2026-11-07, a developer's switch)

`FORGE_TEXTURE_FEEDBACK=1`, on the private district's path at 2560 × 1440 under DLSS Quality:
`textures/need clear` 0.083 ms, `textures/need` 0.001 ms and `textures/need copy` 0.097 ms. The
frame went from 17.10 to 17.43 ms over one run. What it measures is in
`docs/research/memory-streaming.md`, "the textures' feedback".

## The sun's shadow rings (D-108 step 1, 2026-11-09)

RTX 5070 Ti. `r.shadows.mode rings` against `rays`, milliseconds of GPU time per frame over the run; both with SIGMA, the
rings writing what `shadow/trace` writes. Without ray queries they are the sun's only shadow.

| Pass | The city, moving 12 m/s, 1600 x 900 DLAA | A private district's walk, 5,000 frames, 2560 x 1440 DLSS Quality |
|---|---|---|
| `shadow/ring samples`: a blocker search and a point of the sun's disc, per pixel | 0.121 | 0.129 |
| `shadow/ring cull` | 0.070 | 0.150 |
| `shadow/ring draw` | 0.073 | 0.067 |
| `shadow/ring compose`: tiles laid again from the static layer | 0.017 | 0.258 |
| `shadow/ring clears` | 0.004 | 0.083 |
| All of them | 0.285 | 0.687 |
| `shadow/trace` in their place, with rays | 0.127 | 0.280 |

The walk's frame: p50 17.87 ms and p99 20.03 against 18.05 and 20.08 with rays, so no slower for what the rays' pass saves
elsewhere. Its compose is the movers': about 4,000 of them move every frame there, and a mover's tile is laid again.
Memory: 160 MB (five rings, two layers, 2048 x 2048 `D32_SFLOAT`) when the rings are first turned on, and 18 MB of transients.

The lamps' atlas (D-108, step 2). RTX 5070 Ti, a private district's room, 2560 x 1440 DLSS Quality, 203 lamps in the frame's list
and 48 shadowed. `r.shadows.mode rings` against `rays`, without ReSTIR, milliseconds of GPU time per frame over 238 frames. The `shadow/ring`
zones hold the sun's rings and the atlas's chains together.

| Pass | Rings and atlas | Rays |
|---|---|---|
| `shadow/lamp rays`: with the atlas, its search and one tap | 0.890 | 1.339 |
| `shadow/lamp filter` | 0.255 | 0.304 |
| `shadow/lamp spread` | 0.155 | 0.179 |
| `shadow/ring cull` | 1.165 | |
| `shadow/ring draw` | 0.566 | |
| `shadow/ring clears` | 0.240 | |
| `shadow/ring compose` | 0.229 | |
| `shadow/ring samples` | 0.166 | |
| `shadow/atlas compose`: slots laid again from the static layer | 0.058 | |
| `shadow/trace` | | 0.474 |
| The frame | 17.80 | 17.44 |

A 25 s walk at 1280 x 720 DLSS Quality: p50 7.60 ms and p99 9.61 against 7.50 and 8.97 with rays. Memory: 134 MB for the atlas's two
layers of 4096 x 4096 `D32_SFLOAT`, as soon as the rings are on, even with `r.shadows.atlas 0`.

The screen's reflections (D-108, step 3). RTX 5070 Ti, milliseconds of GPU time per frame, `r.reflections.mode screen` against `rays`:

| Pass | The city, 1600 x 900 DLAA | A private district's walk, 1280 x 720 DLSS Quality | Its bar, 2560 x 1440 DLSS Quality |
|---|---|---|---|
| `shading/reflections`: with the screen, the march, with rays, the rays | 0.225 against 0.333 | 0.027 against 0.065 | 0.121 |
| `shading/reflection colour`, `shading/reflection depth`: the two pyramids | 0.031, 0.027 | 0.018, 0.010 | 0.036, 0.024 |
| `reflections/cube prefilter`, over the frames | | 0.002 | 0.006 |

The walk's frame: p50 7.32 ms and p99 9.17 against 7.33 and 9.21 with rays. A cube's face is drawn with a chain of the rings' culls (`shadow/ring cull`, `shadow/ring draw`), its other passes under "reflections/cube" and the camera's "shading/" names; at the default of one face a frame the bar's frame is 17.54 ms against 17.80 with the mirror rays. Memory: 45 MB for the atlas (2048 x 2048 `RGBA16F`, 5 levels), made when a scene gives cubes.

The indirect light without rays (D-108, step 4). RTX 5070 Ti, milliseconds of GPU time per frame, `FORGE_NO_RAY_QUERY=1`:

| Pass | The city's street, 1600 x 900 DLAA | A private district's bar, 2560 x 1440 DLSS Quality |
|---|---|---|
| `gi/screen trace`: the near light's bitmask, at half resolution | 0.069 | 0.091 |
| `gi/screen keep`: the frame's colour kept at half resolution for the next | 0.030 | 0.036 |
| `gi/screen filter`, `gi/screen history`, `gi/screen depth` | 0.026, 0.006, 0.005 | 0.029, 0.009, 0.009 |
| `reflections/cube prefilter` (now with the diffuse level), `reflections/cube face`, over the frames | 0.004, 0.004 | 0.019, 0.004 |

Since #468 (2026-12-27) a sample reads the kept light from the four kept texels round its place, those of its own
surface, where it sampled one: on the RTX 5060 Laptop, the village's hall at 15:00, 800 x 450, `gi/screen trace` goes from
0.081 to 0.096 ms (one run each). The table's figures are the RTX 5070 Ti's from before it.

The near light costs 0.14 to 0.17 ms in all. The street's frame is 2.79 ms with it and 2.64 without, against 5.94 with rays and probes;
the bar's 9.6 ms against about 17 traced. A street cube's bounce rounds are three more rounds of its six faces in the frames after its
first, through the rings' chains (`shadow/ring cull`, `shadow/ring draw`). Since #416 (2026-12-04) the third round sums the bounces to
come (`reflections/cube diffuse`, one workgroup a finished cube, under a microsecond over the frames), and a room is drawn once more
when a room beside it settles; in the village's living room on the RTX 5060 Laptop at 800 x 450 the GPU's median frame is 7.0 ms
against 7.4 before (a face no longer draws the furniture). The openings' light and the sun's patches (#417, `r.gi.portals`) are in the
resolve: there `shading/standard` is 2.2 to 2.4 ms against 1.9 to 2.1 with them off, in the hall and in the living room (0.2 to
0.3 ms; a tenth of a millisecond is the run-to-run noise), a pixel in a room taking up to eight flat patches' light (the exact
polygon near, its middle's far); a pixel outside pays nothing. Kept beside the cubes' records: in them, the resolve copied 576
bytes for every cube a pixel looks through and cost 0.4 ms more. Memory: three half-resolution `RGBA16F` images (the kept
light and two of history), 8.6 MB at 1600 x 900, made when the near light is first on.

The no-ray path complete (D-108, step 5). The private district's bar with its smoke and its fog, 2560 x 1440 DLSS Quality, `FORGE_NO_RAY_QUERY=1` against the traced path:

| Pass | Without rays | Traced |
|---|---|---|
| `fog/light`: the sun from the rings, the strong lamps through the lamps' atlas, the cubes' light | 0.391 | 0.412 |
| `particles/advance` (on the graphics queue with the rings) | 0.002 | 0.001 |
| `particles/draw` | 0.129 | 0.113 |
| The frame | 11.76 | 18.03 |

D-108's tables' runs (1600 x 900, the anti-aliasing off, the frame's GPU ms without rays against traced, over four times of day each): the city's street 2.1 to 2.3 against 5.5 to 6.0, its avenue 2.1 to 2.3 against 5.4 to 5.7, the city from above 2.7 to 2.9 against 5.6 to 6.0, the private bar 9.1 to 9.9 against 15.7 to 16.7.

Both tiers on an RTX 5060 Laptop GPU (8 GB, driver 621.24, 2026-11-21; 1600 x 900, the anti-aliasing off, best of two runs each, `--set r.rays=0` against the default; milliseconds of GPU time per frame):

| View | Traced | Without rays | Traced: the largest zones | Without rays: the largest zones |
|---|---|---|---|---|
| The city (`city-blocks`, its start view, 1,200 frames) | 13.14 | 8.13 | `gi/probe rays` 4.41, `shading/standard` 2.85, cluster cull 1 1.07, `shading/reflections` 1.05, `gi/probe blend` 0.95 | `shading/standard` 1.82, cluster cull 1 0.74, `shading/reflections` 0.71, `meshlet pass 1` 0.56, `shadow/ring samples` 0.43 |
| The village's street (`city-plan --village 600 --time-of-day 0.75`, 900 frames) | 15.67 | 9.34 | `gi/probe rays` 5.85, `shading/standard` 4.34, `meshlet pass 1` 2.51, `gi/probe blend` 1.43, `shadow/trace` 0.88 | `shading/standard` 2.75, `meshlet pass 1` 2.33, `shadow/ring samples` 0.46, `sky/clouds` 0.41, `ao/gtao` 0.34 |
| A room of the village | 17.59 | 14.73 | `shading/standard` 5.13, `gi/probe rays` 4.88, `gi/probe blend` 1.72, `shadow/lamp rays` 1.66, `shadow/lamp filter` 0.75 | `shading/standard` 6.60, `shadow/lamp rays` 2.19, `shadow/lamp filter` 0.81, `meshlet pass 1` 0.59, `shadow/lamp spread` 0.50 |

Video memory in use: 1.3 to 1.7 GiB of a 7.1 GiB budget in these views, the same in both tiers within 40 MiB. To look at next: the room without rays, where `shading/standard` costs 1.5 ms more than traced.

**The cubes' grid (#426, 2026-12-08).** That room's extra cost was mostly the reflection cubes' lookup: every pixel looped over the 32 nearest cubes to find the volumes it stands in. A grid over their footprints (64 x 64 cells, each naming up to 8 cubes in the list's order, `GpuCubeSet::cells`) lets a point loop over its cell's. Same machine and settings as the table above (1600 x 900, the anti-aliasing off, 900 frames, 18:00, one run each; every image the same to the pixel):

| View, without rays | `shading/standard` | The frame |
|---|---|---|
| A room of the village (`--view=72.0,1.6,-173.6,56.0,-12`) | 8.33 → 7.64 | 17.34 → 16.61 |
| The village's house front (`--view=77.2,1.7,-183.9,146.8,0`) | 7.44 → 6.56 | 16.72 → 15.75 |
| Its main street (`--view=-79.8,1.7,-272.0,-98.3,0`) | 3.54 → 3.13 | 11.88 → 11.53 |
| Its green (`--view=12.9,1.7,-226.0,176.1,-5`) | 4.92 → 4.05 | 13.65 → 12.82 |
| The city's street (`city-blocks`, `--view=-8,1.7,1135,-50,10`) | 1.25 → 1.27 | 7.38 → 7.54 |
| The house front, traced | 5.77 → 5.74 | 19.82 → 19.57 |

What is left of the room's extra cost: the openings' light (`r.gi.portals`, 1.0 ms) and the lamps' atlas (`shadow/lamp rays`, 2.2 ms).

**By day the rooms' lamps leave the street (#427, 2026-12-08).** Without rays a street's pixels took the lit rooms' lamps behind the facades (no regions without probes) and paid their shadows: the house front at 15:00 took 15.75 ms, 10.30 with `--no-lamps`. A point in no room's box now takes the outside's lamps while the key light is over 10 000 lux: 12.90 ms, `shading/standard` 6.56 → 5.15, `shadow/lamp rays` 1.77 → 0.76, `shadow/lamp filter` 0.67 → 0.40; the image the same to the pixel, the night untouched. With each room's cube carrying its region, a point in a room takes its room's lamps alone by day: the room at 15:00 16.73 → 13.67 ms (`shading/standard` 7.74 → 5.99, `shadow/lamp rays` 2.23 → 1.03), the house front 12.56. By night too (the same day): at midnight, no anti-aliasing, the door view 13.60 → 11.89 ms, the room 13.66 → 12.19, the hall 13.70 → 11.86 (`shading/standard` 6.24 → 5.19, `shadow/lamp rays` 1.52 → 0.92), the house front 14.02 → 13.79.

**A point in a room takes its rooms' cubes alone (#429, 2026-12-08).** Before the pick, a look through the point's cell for a room's box that holds it (`cube_pick_among`). The village's hall at midnight without rays (`--view=73.9,1.6,-175.8,146.8,-5`, 1600 x 900, DLSS, 600 frames, one run each): `shading/standard` 7.10, 7.27, 7.24 and 7.17 ms before; 7.39 and 7.38 after, some 0.18 ms more; no other pass moved. The same rule folded into the pick's one loop: 7.44 and 7.25.

**A lit house's light on the street (#430, 2026-12-08).** The street before a house's ground-floor openings takes that storey's lamps (their shadow rays through the openings), and each open lit door is a flush lamp of the outside, without a shadow. The village's house front at midnight (`--view=77.2,1.7,-183.9,146.8,0`, 1600 x 900, DLSS, 600 frames, two runs each way): traced 25.38 and 25.30 → 26.51 and 27.13 ms (`shading/standard` 6.82 → 7.70 and 7.87, `shadow/lamp rays` 2.21 → 2.57 and 2.62); without rays 17.62 and 18.21 → 18.36 and 18.30 (`shading/standard` 6.39 and 6.59 → 6.79 and 6.74, `shadow/lamp rays` 1.57 and 1.61 → 1.70 and 1.71). From 12 m over the junction (`--view=21.6,12,-36.5,-0.0,-30`): traced 25.39 and 25.00 → 25.39 and 25.65, without rays 20.05 and 20.16 → 20.07 and 19.98. Every storey's lamps before a house, first, cost twice the throws' share; the doors as flat lights with shadows, three times the glow's. The same evening, after dark alone and the glows their houses': at noon the house front the same (traced 22.16 and 22.38 ms, without rays 14.76 and 15.20), where it had taken 3.4 and 1.6 ms more; at 18:00, 20:00 and midnight traced +1.0 ms (`shading/standard` +0.6, `shadow/lamp rays` +0.3), without rays +0.2 to +0.4.

**Without rays, a point of no region by its column (#430, 2026-12-08).** Outside at night a point has no region and weighed every lamp of the frame's set; it takes its column of the lamps' grid (#386) now, built whatever the lamps' regions. The village's house front without rays, the picture the same to the pixel: noon 15.14 → 14.76 ms, 18:00 24.37 → 22.88 (`shading/standard` 10.63 → 9.64, `shadow/lamp rays` 3.89 → 3.31), 20:00 24.78 → 22.92.

**Without rays a drawn curtain stops its room's light (#469, 2026-12-27).** The curtain's glass stands in the rings', the lamps' atlas's and the cubes' faces' draws, and a point outside a room's box looks through that room's openings for a shut one it stands past (`cube_past_its_opening`, up to sixteen records, for the points within a room's reach alone). The village's house front at 21:00, 800 x 450, the laptop, two runs each by turns: `shading/standard` 1.542 and 1.527 → 1.575 and 1.568 ms, `shadow/ring draw` 0.388 and 0.389 → 0.421 and 0.396, the frame 7.67 and 7.59 → 7.75 and 7.67.

**Past its box a room's cube lights its openings alone (#471, 2026-12-27).** A point outside a room's box looks through that room's openings' outlines (`cube_reaches_out`: up to sixteen, two records each, 16 KB more in the cubes' table), in place of #469's look through its patches. Within the runs' spread: `shading/standard`, the laptop, 800 x 450, two runs each by turns, the village's room at 15:00 1.462 and 1.466 → 1.459 and 1.463 ms, its house front at 21:00 1.564 and 1.503 → 1.575 and 1.576.

**Without rays the outer face of an outer wall takes the street's lamps (#472, 2026-12-28).** One more test for a point within half a metre of a room's box and outside it (`cube_in_room`), and the street's lamps where the room's were on such a wall's outer face. Within the runs' spread: the village's garden view at 21:00, the laptop, 800 x 450, two runs each by turns, `shading/standard` 1.257 and 1.242 → 1.269 and 1.240 ms, `shadow/lamp rays` 0.229 and 0.219 → 0.241 and 0.230, the frame 7.63 and 7.47 → 7.81 and 7.54.

**By night the street lamps' light comes back through the heights' march (D-122, #472, 2026-12-29).** A blocked direction's face takes the street lamps of its column of the lamps' grid (`hit_lamps`: a column's few lamps, an inverse square and a beam each), in the camera's march and in the panes'. The village at 21:00, the laptop, `r.gi.heights_lamps` off and on, two runs each by turns, `gi/height trace` and `gi/height filter` together (the two swap between runs): the garden view at 1600 x 900 1.22 and 1.21 → 1.29 and 1.28 ms, the junction view 1.42 and 1.47 → 1.52 and 1.59; the garden's march at 800 x 450 0.44 and 0.41 → 0.45 and 0.43. `gi/height panes` 0.008 ms either way. The trial that looked at every lamp of the frame for each blocked direction cost 0.08 to 0.12 ms at 800 x 450. By day the lamps are off and the pass costs what it did.

**The march walks down pyramids of highest points (D-124, #476, 2026-12-31).** A direction from outside every crown goes from cell to cell of the levels' pyramids (`height_walk`, 48 cells at most; a plant's own leaves keep their steps). The village at 15:00, the laptop, 1600 x 900, `--set r.rays=0`, two runs each by turns, `gi/height trace` and `gi/height filter` together (the two swap between runs), `r.gi.heights_walk` off and on: the main street 1.45 and 1.44 → 2.22 and 2.19 ms, the garden's tree 2.38 and 2.42 → 3.02 and 2.94, the house 2.04 and 1.96 → 2.72 and 2.67: 1.24 to 1.53 times, 0.58 to 0.76 ms more (2.00, 2.81 and 2.49 as first built that afternoon: the walk then stopped at every trunk past 11 m, #489, and a direction under a canopy goes on now). Two passes make the pyramids for the tiles a frame draws: `gi/height pyramids` (the two levels', 0.003 ms a frame over a standing run, 0.002 over a glide at 20 m/s) and `gi/crown pyramid` (the closed crowns' highest top and lowest underside, for a drawn tile and its eight neighbours: 0.024 and 0.033 ms); made whole they cost 0.87 and 10.4 ms, which the first frame pays once. In that glide at 800 x 450 the frame's median goes 7.70 → 7.95 ms and its 99th percentile 16.7 to 17.2 → 17.7 to 18.4. About 17 MiB (three images of 1024 x 1024 with six levels). Not done: the crowns' pyramid for a neighbour's edge alone, which would cut most of a drawn frame's share. `reports/2026-12-31-height-walk-built/`.

**The crowns as drawn and a finer march (D-123, #473, 2026-12-29).** A march from outside a crown reads the crowns closed, one texel a step (`crown_in`), and a direction that goes the whole reach takes 24 steps where it took 12; a march going up ends at the ceiling of what the levels hold, and a steep direction's steps go to the low ones. The village at 15:00, the laptop, 1600 x 900, `--set r.rays=0`, two runs each by turns, `gi/height trace` and `gi/height filter` together, before (`r.gi.heights_undersides 0`, `r.gi.heights_spread 0`, `r.gi.heights_steps 12`: the frame as it was, to the pixel) and now: the main street 0.81 and 0.79 → 1.28 and 1.28 ms (the frame 15.66 and 15.54 → 16.35 and 16.54), the garden under its tree 1.49 and 1.49 → 2.11 and 2.11 (16.85 and 16.94 → 17.79 and 17.72). With every direction at 24 steps (`r.gi.heights_spread 0`) 1.41 and 2.29: the spread saves 8 to 9 %. The new model's marches run longer: fewer end in a crown. Three small passes make the levels ready: `gi/crown close`, over the ground a tile was drawn on that frame (0.002 ms averaged; 0.38 ms when every crown is closed again, once, when the image is new or its floor moves), `gi/height tops`, a workgroup a drawn tile (0.001), and `gi/height ceiling`, one thread a frame (0.007 to 0.013). Memory: the plants' undersides, 2048 x 2048 `D32_SFLOAT`, and the closed crowns, 2048 x 2048 `R16G16_SFLOAT`, 16 MiB each; the tiles' tops, 772 bytes. The table below was measured at 12 steps. A closed crown twice as dense and a wall's own reflectance for the sun's light (#474, the same day) cost nothing: the march and its filter, two runs each by turns, 1.21 and 1.21 → 1.16 and 1.21 ms on the main street, 2.02 and 2.01 → 1.96 and 1.94 under the garden's tree (the marches end sooner in a crown).

**The probes outside see a lit room (D-112, 2026-12-08).** An outside probe's hit in a room's volume looks up its region (`probe_hit_region`, one `region_at`) and takes that room's lamps. The village's house front at midnight, traced: `gi/probe rays [compute]` 7.22 → 7.24 ms on the async queue (7.03 and 7.16 in other runs: the spread), the frame 26.48 → 26.36.

The light the city leaves a surface (D-108, step 6, `r.gi.heights`). RTX 5060 Laptop GPU, 1600 x 900, the anti-aliasing off, milliseconds of GPU time per frame over 298 frames, `--set r.rays=0`; the passes from one run, the frame from two, which differ by up to 0.8 ms:

| Pass | The city's street, evening | Its avenue, noon | The city from above, noon | The village's street | A room of the village |
|---|---|---|---|---|---|
| `gi/height trace`: one half-resolution pixel in four, four directions each, twelve steps against the heights | 0.254 | 0.314 | 0.429 | 0.388 | 0.282 |
| `gi/height filter`: the nine marched pixels round each half-resolution pixel | 0.098 | 0.098 | 0.117 | 0.119 | 0.285 |
| `gi/height history`, `gi/height depth` | 0.021, 0.012 | 0.023, 0.012 | 0.026, 0.015 | 0.028, 0.015 | 0.026, 0.018 |
| The frame with it (two runs), without it, and traced | 6.16 and 6.40, 5.79, 12.95 | 6.52 and 6.81, 6.09, 13.11 | 8.92 and 9.43, 8.49, 12.93 | 10.75 and 11.50, 9.98, 16.86 | 15.54 and 16.20, 14.48, 18.52 |

The passes cost 0.4 to 0.6 ms; the resolve's five reads a pixel are within the runs' spread. Every half-resolution pixel marched each frame with eight directions, as first designed, cost 3.0 ms in `gi/height trace` from above (the frame 12.25 against 8.59); four directions on every pixel 1.67, two with eight steps 0.85; one pixel in four with eight directions 0.79. The heights' two levels are drawn once, with the rings' chains (`shadow/ring cull`, `shadow/ring draw`), then a tile at a time as the camera moves on. The plants' tops (#418) are one more level, drawn the same way; a march through crowns costs 0.04 to 0.10 ms more in `gi/height trace` and `gi/height filter` together (0.48 against 0.44 ms in the village's garden, 0.57 against 0.47 on a house's front, at 800 x 450). Memory: the two levels and the plants' tops, 2048 x 2048 `D32_SFLOAT` each, 48 MB; at half resolution two `RGBA16F`, two `R32F` and two `RG16F` images of history, 11.5 MB at 1600 x 900; made when the light is first on.

## Thin occluders out of the occlusion (D-117, #442, 2026-12-13)

The village's walk (#442's view, `--clouds 0`, an 800 × 450 window, 1000 × 563 at the laptop's
125 %), the laptop power-capped: the `ao/*` zones over 64 frames, without the mask
(`r.ao.thin_materials 0`) and with it.

| Frame | `ao/thin mask` | `ao/depth chain` | `ao/gtao` | `ao/denoise` | Together |
|---|---|---|---|---|---|
| 40, without / with | — / 0.108 | 0.096 / 0.026 | 0.168 / 0.159 | 0.041 / 0.032 | 0.31 / 0.33 |
| 60, without / with | — / 0.105 | 0.117 / 0.026 | 0.172 / 0.161 | 0.033 / 0.031 | 0.32 / 0.32 |
| 80, without / with | — / 0.126 | 0.168 / 0.027 | 0.155 / 0.167 | 0.036 / 0.033 | 0.36 / 0.35 |

The first pass to read the visibility buffer takes the wait for it: the mask now, the depth chain
before. A scene without a thin row draws no mask.

**The railings' shade** (D-117's second step, 2026-12-22): an occlusion decal behind each balcony,
one more texture read in the decals' walk for a pixel inside one. The village's house view
(balconies close by), 1280 × 720, 500 frames, the laptop, two runs each: `shading/standard` 4.253
and 4.246 ms without (`--railing-shade 0`), 4.284 and 4.281 ms with, +0.03 ms; the frame 19.0 to
19.2 ms either way. The bake, once a size of balcony, comes from the texture cache after the
first start.

## Where the impostors' pass spends its time (D-120 step 1, #449, 2026-12-20)

The laptop (RTX 5060 Laptop), the village at 15:00 without clouds, a 1280 × 720 target, the
probes alone, 400 frames at a fixed step; `reports/2026-12-20-impostor-bands/`. Two trial
switches in `impostor_draw.slang` (reverted) split `impostors/draw`: every fragment discarded
before any work, and every fragment discarded after an empty pixel's work (the crossing's
noise, the point on the plane, the three frames' places and reads).

| View | The pass | The floor (nothing shaded) | An empty pixel's work, every fragment | The kept pixels' lighting |
|---|---|---|---|---|
| The air | 1.04 ms | 0.19 | 0.12 | 0.73 |
| The main street | 0.65 | 0.45 | 0.04 | 0.16 |
| The green | 0.56 | 0.45 | 0.02 | 0.09 |
| The air, `--twig-leaves` | 2.15 | 0.19 | 0.13 | 1.83 |

- **The lighting is the pass from the air:** seven tenths of it, and more with the shoots, whose
  sun goes through the crowns' volumes (D-115).
- **The empty pixels are a tenth of it at most,** so shapes fitted to the trees (D-120) would
  save under a twentieth: they leave out about a third of the fragments, on trees over 32 px.
- **The floor is most of the pass at street level:** 0.45 ms with nothing shaded, where the air
  has 0.19 with many more impostors on screen (#450).

**The floor is the probes' lookups in the vertex shader** (#450, the same day): each of a tree's
six vertices looked the probes up twice, for every tree whose impostor had begun, on screen or
behind the camera. With the lookups out the street's floor is 0.08 ms (0.06 with nothing drawn).
Looked up at each triangle's first vertex alone (a flat varying takes it for the triangle) and
only for a tree whose quad can be on screen, the same pixels on the three views:

| View | `impostors/draw` before | After |
|---|---|---|
| The main street | 0.65 ms | 0.55–0.57 |
| The air | 1.04 | 0.99–1.00 |
| The green | 0.56 | 0.34 |

A vertex that skips the lookup still waits for those of its batch that do not: the street kept
about 0.16 ms of lookups.

**One lookup a tree, in a pass of its own** (`impostors/light`, #450, the same day): a compute
pass before the draw looks the probes up once for each tree drawn whose quad can be on screen
and writes its two lights; the draw's vertices read them.

| View | `impostors/draw` at first | The lookups once a triangle | `impostors/light` + `impostors/draw` now |
|---|---|---|---|
| The main street | 0.65 ms | 0.55–0.57 | 0.05 + 0.39 = 0.45 |
| The air | 1.04 | 0.99–1.00 | 0.02 + 0.94 = 0.96 |
| The green | 0.56 | 0.34 | 0.03 + 0.25 = 0.28 |

- **The picture:** each tree's light is within a thousandth of the vertex shader's (a trial that
  painted any other tree red painted none). The frame differs from the one before at the noise
  floor: 1 to 26 pixels of 921,600 over two levels, about 1 % by one level, spread evenly over
  the whole frame (the sky too) and as many brighter as darker, the means the same to four
  decimals; the last bits of a few trees' light move the meter's.
- **Checked:** the validation layer with its synchronisation checks, the async frame and the
  serial one, and the tier without rays (no probes: no pass, the open sky's light as before).

**The sun's rays are half of what is left** (#451, the same day; a trial with the sun whole and
no ray): `impostors/draw` 0.94 → 0.48 ms from the air, 0.39 → 0.23 on the main street, and
2.06 → 0.49 from the air with `--twig-leaves`, whose rays cross the crowns' volumes.
- **Skipping the rays no term uses saves nothing here** (tried, not kept;
  `reports/2026-12-20-impostor-bands/ray-skip.patch`): where the leaves face away from the sun
  and the view is not towards it, the diffuse light, the highlight and the light through the
  leaves are all zero. The same picture, and 0.94 → 0.93 from the air, 0.39 → 0.42 on the
  street, 0.25 → 0.27 on the green (noise); with the shoots 1.90–2.06 → 1.81–1.87, part of it
  measured under the laptop's power cap. Few pixels qualify from these views, and a pixel that
  skips its ray waits for those of its batch that trace theirs.
- **What would cut them** is fewer rays, not fewer wasted ones: a ray a block of pixels or a
  few a tree, kept over frames. That changes how a far crown's shadow looks, so it is a
  decision (#451).

## Not measured yet

- **Streaming**: residency pools, request queue depth, drive and decompression throughput.
  These arrive with the streaming work (D-018, Phase 9) as lines of the memory group.
- **Job system**: worker occupancy per frame — arrives with the simulation phase (Tracy shows
  it already under `--features profiling`).
- **Presentation latency**: the time from submit to scan-out — once the render thread exists.
- **Allocations per frame** (2026-10-25, the audit's §2.2): with `--features forge-app/alloc-count`
  the process's allocator counts every heap allocation, and a run logs the mean per frame over
  the frames after the first sixty at exit (`allocations: N per frame over M frames`). The rule
  it serves: a steady frame allocates next to nothing. Not measured yet on the main machine; the
  known per-frame allocations are the render graph's compile (`graph.rs`: the schedule, the
  placement, two `decl.clone()` per pass and the pass bodies' boxes) and the profiler's
  `format!` counters.
