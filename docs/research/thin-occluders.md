# Thin occluders in the screen-space occlusion: prior art, patents and a proposal (#442, D-117)

The question (#442, the owner walking past the village's balconies on the laptop, 2026-12-12): "it
looks too dark between the bars sometimes", "it's moving with the camera movement". Forge's
occlusion (D-030, `shaders/gtao.slang`, a port of Intel's XeGTAO) takes every depth sample for
solid down to the surface, so a railing's bars 0.76 m before their wall shade it as a panel would,
in a patch shaped like the bars' outline on the screen, which slides over the wall as the camera
moves. XeGTAO's thin occluder compensation (`r.ao.thin`) clears the bars only at strengths that
flatten a hall's corners; it cannot tell a bar from a wall that runs towards the camera (D-030's
amendment of 2026-12-13). A remedy has to know what is thin, not only how far a sample stands
before the surface.

Written 2026-12-13. The measurements and the models are mine, on the laptop (RTX 5060 Laptop GPU,
the path without the traced bounce, where the fault shows); the scripts and the picture are in
`reports/2026-12-13-thin-occluders/`. The published methods and the patents were gathered by a
research agent the same night (web search and the sources' own pages), with searches of my own for
§6 and a second read of the patent §7 flags. Not legal advice.

**Since** (D-117, 2026-12-13): A is built, on the kit's railings. The ratio of §1 went from 0.41
to 0.94 at 15:00 (0.94 at noon, 0.93 at the horizon; the path 0.76, 0.71, 0.83), steady over the
walk within 0.06, the corners of the map check unchanged; H is the next step if the owner wants
the railing's own shade back.

**In short:** the railing does shade its wall (by the path, about 0.4 stop), and the occlusion as
built takes 0.9 stop more, on the bars' outline rather than where the railing stands. No single
thickness, the published bitmask's or any other, clears the bars and keeps a hall's corners; a
thickness known per material does. Recommended: thin materials left out of the depth the occlusion
reads (§8, A), which changes nothing where no thin thing stands. No patent was found on it, with a
weak search (§7).

## 1. The fault measured against the path tracer

The walk of the issue (`--village 600 --time-of-day 0.75 --fixed-step
--view=77.2,1.7,-183.9,-123.2,0 --walk=1.17,0.77 --walk-start`, frame 60, `--clouds 0`, an
800 × 450 window, which is 1000 × 563 at the laptop's 125 %), three runs: the tier as it is
(occlusion reaching 1.5 m, the probes lighting alone: no NRD), the same with `r.ao 0`, and Forge's
path for the diffuse light (`r.gi.reference 4`, 32 rays a pixel). The light read from the linear
captures (`--capture-linear`, cd/m², luminance), on the wall pixels only: a region's pixels brighter
than half its 90th percentile in the `r.ao 0` capture, the same pixels in all three (`bars.py
masked`). The facade is in shade at this hour (no sun shadows on it in the path's frame): the sky
and the probes light it, and the occlusion scales all of that light.

| Region (1000 × 563 frame) | As it is | `r.ao 0` | The path |
|---|---|---|---|
| The wall between the bars, the railing's left end (828, 140, 34 × 32; 237 wall pixels) | 592 | 1560 | 800 |
| The wall beside the balcony, same height (810, 135, 10 × 37) | 2250 | 2414 | 1640 |
| The wall above the railing (832, 80, 26 × 40) | 2428 | 2503 | 2024 |

The tier's light and the path's differ overall (the wall beside the balcony 1.47 times brighter in
the tier, the wall above the railing 1.24: the probes' level without the bounce, not this note's
subject), so the comparison is between ratios: between the bars over beside, divided by the same
ratio with `r.ao 0` (which takes out the anti-aliasing's blur of the dark bars into the gaps, alike
in all three).

| | Between the bars, against beside, against no occlusion |
|---|---|
| As it is | **0.41** (0.263 / 0.646) |
| The path | **0.76** (0.488 / 0.646) |
| No occlusion | 1 |

So the railing does shade the wall behind it: by the path a quarter of the light, about 0.4 stop.
The occlusion as built takes 0.9 stop more than that. "No occlusion" (the issue's 83 against 63 in
sRGB levels) is not the target; a shade of about 0.76 that stays on the wall where the railing is,
whatever the camera does, is. Picture: `reports/2026-12-13-thin-occluders/balcony-bars-path.png`
(each frame metered on its own, so read the numbers above, not the picture's levels).

**A ray estimate agrees** (`balcony-3d.js`): cosine-weighted rays from the wall behind the kit's
balcony module (`modules.rs`, `balcony`, an opening 1.2 m wide: a railing 1 m high, 0.76 m out,
3 cm bars every 12 cm), a hit weighted by GTAO's falloff (full to 0.84 m, none past 2.19 m). The
wall sees 0.57 to 0.68 of the sky with the slab and the railing, 0.79 to 0.92 with the slab alone:
the railing takes 25 to 31 % of it (the bars 21 to 26 %, the rails the rest).

**Where the 0.9 stop comes from.** GTAO's own visibility there, before XeGTAO's final power, is
about 0.65 (the occlusion leaves 592 / 1560 = 0.38 of the light; 0.38^(1/2.2)), close to the rays'
0.57 to 0.68: its three steps under-count the occlusion
(§3's model: a corner's 0.42 against the rays' 0.14) about as much as the bars' false solidity
adds to it. The power 2.2 (`FINAL_VALUE_POWER`, XeGTAO's default) then darkens every occlusion,
the bars' with the rest. The fix proposed here leaves the power alone: it is in every image the
owner has accepted.

**The patch moves because it is the bars' outline, not their shade.** A wall pixel takes the bars'
occlusion only when the bars stand next to it on the screen, and then as a solid wall 0.76 m out.
The bars stand 0.76 m before the wall, so as the camera moves their outline slides across it
(parallax), and the dark patch with it. The true shade stays on the wall.

## 2. What the occlusion and the frame know before `ao/gtao`

- **The occlusion** (D-030): a depth chain of five levels (each a 2 × 2 average weighted towards the
  near samples, so a thin occluder survives), 3 slices and 3 steps a side, the steps crowded
  towards the pixel (s²), a horizon per side, the cosine-weighted arc between the horizons integrated
  analytically, a 3 × 3 denoise. `ao/gtao` costs 0.34 ms at 1600 × 900 on the laptop without rays
  (`docs/PROFILE.md`). `r.ao.thin` (XeGTAO's compensation) is built and off.
- **A visibility bitmask already runs in Forge**, for light, not occlusion: D-108 step 4's near light
  without rays (`shaders/screen_gi.slang`), half resolution, 2 slices and 6 steps a side, 32 sectors,
  one guessed thickness of 0.4 m. Its patent search is still owed (D-108, "Still owed").
- **The frame, before the occlusion runs:** the depth; the visibility buffer (`visible_slot << 7 |
  triangle`, `forge_render::visibility`); the visible-cluster list (`instance`, `meshlet | flags`);
  the instances' records, which name their first material row; each cluster's section word
  (`triangle_section`: a triangle's section of the two a cluster may hold); the material rows with
  their flags. The resolve walks this chain for every pixel already (`meshlet.slang`, the
  `Material mat = f[0].materials[inst.material + triangle_section(...)]` lines). And the cluster
  culling already folds material flags into a cluster's own (`cluster_cutouts`: masked,
  double-sided, drawn after), which is where a "thin" flag would go.
- **What is thin in the village** is known by material, not by shape: the kit's `METAL` section is
  the railings and nothing else (`modules.rs`), `GRILLE` their card form; the lamps' posts, fence
  bars and sign posts are their own materials. What is thin but lies against a wall (window frames,
  open shutters) is a contact, and its occlusion is right as it is. Leaf cards are thin and stand
  free, but their occlusion is the owner's choice (D-030's amendment of 2026-12-09, "keep it anyway"):
  they stay out of this.

## 3. A model of one slice

`slice-model.js` follows `gtao.slang` on one slice along the screen's x (the s² steps and their
noise, whole-pixel offsets, the falloff, the horizons and the arc's integral, the final power) in 2-D
scenes, averaged over 64 values of the step noise, and compares it with variants and with rays cast
in the slice. Two scenes: **the bars** (a horizontal slice through a wall pixel seen between two bars
of a comb 0.8 m out, the camera 3 m from the wall at 50° and 6 m at 30°) and **a hall's corner**
(the slice through a floor pixel near a wall, which in such a slice is a wall running along the view
axis; the pixel 0.1 to 0.3 m from it). It is a slice, not the 3-D frame: the bars' row is the
slice's worst case (a vertical slice meets only the rails), so its "reference" is darker than §1's
measured shade. It is for comparing methods, not levels. Selected rows (`slice-model.txt` has all):

| Method | Bars, 3 m, 50° | Bars, 6 m, 30° | Corner, 3.5 m, 0.1 m | Corner, 3.5 m, 0.3 m | Corner, 6 m, 0.2 m |
|---|---|---|---|---|---|
| Rays in the slice, GTAO's falloff | 0.44 | 0.46 | 0.14 | 0.20 | 0.19 |
| **GTAO as built** | **0.20** | **0.37** | **0.42** | **0.63** | **0.76** |
| `r.ao.thin 1.5` | 0.78 | 0.86 | 0.80 | 0.93 | 0.93 |
| Jimenez's horizon decay 0.3, every sample | 0.43 | 0.57 | 0.70 | 0.79 | 0.88 |
| Jimenez's horizon decay 0.6, samples at the falloff's full weight only | 0.23 | 0.48 | 0.42 | 0.63 | 0.76 |
| GTAO as built at 8 steps | 0.04 | 0.05 | 0.18 | 0.39 | 0.46 |
| Bitmask, one thickness 0.1 m, 3 steps | 0.84 | 0.80 | 0.84 | 0.86 | 0.93 |
| Bitmask, 0.1 m, 24 steps | 0.14 | 0.16 | 0.33 | 0.40 | 0.61 |
| Bitmask, 0.5 m, 3 steps | 0.57 | 0.53 | 0.56 | 0.64 | 0.83 |
| Bitmask, 0.5 m, 12 steps | 0.06 | 0.05 | 0.16 | 0.23 | 0.42 |
| Bitmask, 1 m, 3 steps | 0.29 | 0.30 | 0.27 | 0.42 | 0.70 |
| **A: GTAO, thin samples left out** | **1.00** | **1.00** | **0.42** | **0.63** | **0.76** |
| B: A, and a thin sample's own sectors (3 cm) | 0.98 | 0.98 | 0.42 | 0.63 | 0.76 |
| C: a bitmask with GTAO's falloff, a thickness per surface (bars 3 cm, walls infinite), 3 steps | 0.88 | 0.86 | 0.39 | 0.60 | 0.74 |

What it says:
- **The model reproduces what the engine showed:** `r.ao.thin 1.5` lifts the bars (0.20 → 0.78)
  and the corner almost as much (0.42 → 0.80).
- **One thickness for everything cannot do both** (the paper's bitmask, every thickness from 5 cm
  to infinite at 3, 6, 12 and 24 steps): thin enough to let the light through the bars, it leaves
  gaps between a receding wall's samples and the corner goes flat; thick enough for the corner, each
  bar becomes a block and the bars go darker than today as the steps grow (0.5 m at 12 steps: 0.06).
  In a corner and behind a railing, the samples meet the same thing: something well in front of the
  surface, far along the view axis.
- **Jimenez's horizon decay** (§4), applied to every sample, lifts the corner more than the bars:
  XeGTAO's falloff already lowers a far sample's horizon, and the decay takes that for a gap behind a
  thin thing. Judged only on the samples inside the falloff's full range, it leaves the corners to
  the last digit, as the memo says it should, but hardly lifts the bars (0.20 → 0.23): three steps a
  side seldom land on the wall beyond a bar.
- **More steps make the bars worse,** not better (8 steps: 0.04): the horizon finds more bars.
- **A thickness per surface separates them:** walls stay solid, so the corners are GTAO's to the
  last digit (A, B) or within the sectors' rounding (C); the bars let the light through.
- **At three steps, a thin sample's own sectors add almost nothing** (B: 0.98 against A's 1.00): a
  3 cm bar at 0.8 m spans 2 to 4° of the slice's 180°, and three samples a side cannot count a comb
  of them. Getting the bars' true share (§1's 0.76) from the screen needs a thin sample to stand for
  the stretch of screen it samples, or many more samples.

## 4. Published remedies

Marked *read* (the page or paper fetched), *search-recorded* (a search result only) or *from
memory*.

**The visibility bitmask** (Therrien, Levesque, Gilet, "Screen Space Indirect Lighting with
Visibility Bitmask", The Visual Computer 39, 2023, DOI 10.1007/s00371-022-02703-y;
https://arxiv.org/abs/2301.11376, *read*):
- Per slice, 32 sectors of the hemisphere, uniform in angle; a sample covers the sectors from its
  front to its back, the back pushed along the view ray by **one constant thickness** ("We propose
  using a small constant value"), optionally growing linearly with distance. A thickness per pixel
  is left as future work.
- Why small: "over-occlusion around thin objects [is] much more noticeable than light leaks behind
  thick objects". Tested at t = 1, 0.5, 0.25, 0.1 (radius 2), 0.2 for the indirect light.
- 1 slice a pixel, jittered over frames, 8 to 16 samples a side; no falloff; occlusion counted
  without a cosine weight.
- Cost, RTX 2080 at 1920 × 1080: within 0.02 ms of GTAO at the same samples (0.49 against 0.51 ms at
  8 samples, 1.12 against 1.13 at 16, radius 2), the pass being bandwidth-bound; the denoise 0.3 ms.
- Nothing in it on corners or on gaps between samples' sectors on a receding wall. Its slides list
  the light leaking behind hidden surfaces as a limit, with "Deep G-Buffers? (Would also need
  back-faces) / Stochastic Depth?" as possible fixes
  (https://cdrinmatane.github.io/cgspotlight-slides/ssilvb_slides.pdf, *read*).
- **Later:** Blender's cosine weighting of the bits (not in the paper); thickness growing with
  distance (the paper's option, SSRT3, HTrace AO); Björn Ottosson's thickness estimated as the width
  of the surface the successive samples belong to, scaled at random (80.lv, 2025-02-17,
  https://80.lv/articles/screen-space-ambient-occlusion-test-for-upcoming-cozy-city-builder, *read*;
  no costs); a small unreviewed study setting the thickness from how many neighbours share the
  sample's plane (https://github.com/Terrasil/gfx-research-ambient-occlusion, *read*). No
  peer-reviewed follow-up on a thickness per pixel was found.

**GTAO's own thickness heuristic** (Jimenez, Wu, Pesce, Jarabo, ATVI-TR-16-01, §4.3,
https://www.iryoku.com/downloads/Practical-Realtime-Strategies-for-Accurate-Indirect-Occlusion.pdf,
*read*): "since we cannot infer thickness from a depth buffer, thin features tend to cast too much
occlusion". Assuming an object as thick as it is wide on the screen, a step whose horizon is lower
than the last pulls the running horizon down by an exponential moving average; a higher one raises
it as usual. "This heuristic also has the property of not biasing the occlusion results for simple
corners (e.g. walls)". No blend value given. **XeGTAO** keeps it disabled (`#if 0 // this should
match the paper`) and ships its own compensation, the one built as `r.ao.thin`
(https://github.com/GameTechDev/XeGTAO, *read*). **Unreal's GTAO** has `r.GTAO.ThicknessBlend`
(0.5 by default, "Bigger values lead to reduced occlusion",
https://indxzero.github.io/ue544cvarwiki/articles/r.gtao.thicknessblend, *read*; its shader is not
public). Implementers on gamedev.net reported that it barely changed a thin pole (*search-recorded*).

**Real thickness from more depth:**

| Method | What it adds | Published cost |
|---|---|---|
| Bavoil and Sainz 2009, multi-layer dual-resolution SSAO (SIGGRAPH talk) | Depth-peeled layers | not found (talk metadata only) |
| Mara, McGuire, Nowrouzezahrai, Luebke 2016, deep G-buffers (HPG; https://research.nvidia.com/publication/2016-06_deep-g-buffers-stable-global-illumination-approximation, abstract *read*) | A second layer with a minimum separation, in one geometry pass | AO, radiosity and mirrors together 5 ms at 1080p on a GTX 980 (*search-recorded*) |
| Bauer, Knuth, Kuijper, Bender 2013, A-buffer SSAO (https://animation.rwth-aachen.de/media/papers/2013-CADGraphics-MultilayerAO.pdf, *read*) | Per-pixel fragment lists | 9.8 to 16.5 ms at 1280 × 720, Radeon 7850, 16 layers |
| Vermeer, Scandolo, Eisemann 2021, stochastic-depth AO (I3D) | Stochastic layers | about 2 ms at full HD (*search-recorded*) |
| McGuire and Mara 2014, screen-space ray tracing (JCGT, *read*) | A constant thickness per layer, "to match the expected object thickness" | — |
| Unity HDRP's Compute Thickness (*read*) | A thickness per layer in metres, for subsurface and refraction (not occlusion) | — |

**Masks:** Unreal's decals have a screen-space mask mode that fades the occlusion in an area (§6); an
Unreal forum workaround masks receivers by custom-depth stencil; three.js's n8AO can stop an object
*receiving* occlusion (`cannotReceiveAO`), not casting it (https://github.com/N8python/n8ao, *read*).
**No engine found removes thin occluders from the depth the occlusion reads**, which is option A.

**Telling a free-standing thin thing from a wall running towards the camera**, of all the above:
only Jimenez's decay, Ottosson's width estimate and the neighbour study try, all from the depth
alone; only the decay has a production cost, and §3 shows what it does with three steps.

## 5. What shipped engines do

| Engine | Bitmask | Thickness | Slices × steps a side | Source |
|---|---|---|---|---|
| **Blender EEVEE 4.2+** ("horizon scan") | 32 bits; occlusion weighted by a cosine fit, the paper's sector formula corrected | **Near** 0.25 m along the view; **Far** 45°: every sample covers at least 45° of the slice | 2 × 8 | `eevee_horizon_scan_eval_lib.glsl` at v4.2.0, *read*; the manual: Far "Higher values will make the very thin objects block or reflect too much light" |
| **Bevy 0.15+** (VBAO, replaced GTAO; PR 13454, merged 2024-10-02) | one sector a sample (6 at High) | one constant, 0.25 m | High 3 × 3 (the default), Ultra 9 × 3; a 5-level depth chain, full resolution | `ssao.wgsl` at v0.15.0, *read*; reviewers: "looks better in pretty much every case" |
| **SSRT3** (Unity HDRP, MIT, by the paper's first author) | yes | constant, or linear with distance | rotations × steps × 2 | 2 to 3 ms for its whole GI on an RTX 3060, *read* |
| **HTrace AO** (Unity asset) | yes | uniform or linear (0.1 to 0.5); linear "may over-occlude thin geometry" | "2 slices good enough" | *read* |
| **Unreal 5** | no evidence for Lumen's short-range AO (its source is not public); it caps the occlusion on foliage at 0.7 | — | half resolution and a denoiser | *read* (cvar pages, Epic's forum) |
| **Godot** | none found; its SSAO is ASSAO | — | — | *search-recorded* |

**What they share:** every shipped bitmask sets **one thickness for all surfaces**, sometimes
growing with distance, and Blender adds an angular minimum (45°) that closes the gaps on receding
walls and, by its own manual, makes thin things block too much: §3's dilemma, settled by a
compromise. None found uses a thickness per material. No figures were published on corners.

## 6. A static shade from the occluder itself

The other way to give a railing its shade without the screen: store, around the occluder, the
occlusion it casts, and apply it to whatever receives it, whatever the camera does.
- **Kontkanen and Laine, "Ambient Occlusion Fields", I3D 2005**: per occluder, a field precomputed
  in the space around it (a spherical cap's direction and size by direction from the object's
  centre, in cube maps), looked up at the receiver
  (https://users.aalto.fi/~laines9/publications/kontkanen2005i3d_paper.pdf, search-recorded).
- **Malmer, Malmer, Assarsson and Holzschuch, "Fast Precomputed Ambient Occlusion for Proximity
  Shadows", JGT 2007**: the same in a 3-D grid attached to the object
  (https://www.cse.chalmers.se/~uffe/Fast%20Precomputed%20Ambient%20Occlusion%20for%20Proximity%20Shadows-jgt.pdf,
  search-recorded).
- **McGuire, "Ambient Occlusion Volumes", HPG 2010**: a volume per triangle, as shadow volumes,
  analytic occlusion inside it, dynamic meshes
  (https://research.nvidia.com/publication/2010-06_ambient-occlusion-volumes, search-recorded).
- **Unreal Engine's decals** have had an "Ambient Occlusion" blend mode since 4.20 (2018), and a
  "screen space mask" mode that fades the screen-space occlusion in an area
  (https://dev.epicgames.com/documentation/unreal-engine/decal-actors-in-unreal-engine,
  search-recorded).

For Forge: a balcony is one instanced module, its railing the same few sizes everywhere. Its shade
on the wall plane behind it can be baked once per size (`balcony-3d.js` is that bake in a few lines)
and laid as an occlusion decal behind each balcony. D-074's decals change the surface's colour,
which would darken the sunlit wall too; this would need a decal kind that scales only the ambient
light. **Patents:** none found claiming occlusion fields or occlusion decals. The nearest record,
Microsoft's "Pre-computed shadow fields" (US 7,538,766 B2: fields round an occluder for soft
shadows at receivers; filed 2005-06-08, no term adjustment), is past its 20 years (expired by
2025-06-08 at the latest; search-recorded, its legal events not read).

## 7. Patents

Searched 2026-12-13 by the research agent through web search (`site:patents.google.com`, English
and Chinese terms) and the patents' own pages. **The search is weak:** Google Patents' full-text
search needs scripts the agent could not run, its query endpoint was refused, Justia and
FreePatentsOnline answered 403, Espacenet was not tried. "Nothing found" below means nothing turned
up, not that nothing exists. Statuses and expiries are Google's. Not legal advice.

| Patent | Holder | Where; status | What its first claim requires | On the options |
|---|---|---|---|---|
| US 8,878,849 B2, "Horizon split ambient occlusion" (Dimitrov, Bavoil, Sainz) | NVIDIA | US only; filed 2007-12-14; fees paid to the 12th year (2026); active, to about 2032-02-02 | Per pixel, horizon heights and a horizon occlusion term, **and** a "normal occlusion term" ray-marched over patches above the horizon, the two combined (A = 1 − (O_T + O_N)) | GTAO, XeGTAO and a bitmask integrate one horizon or one set of sectors, with no separate term marched above the horizon: on a plain reading, not met (*read*) |
| US 8,698,805 B1, ambient occlusion by volumetric obscurance (Sloan) | Disney | US only; priority 2009-03-23; 12th-year fee paid 2025-09-24; active, to about 2032-12-19 | A sphere round the pixel; the depths in its projection weighted by a density; their distances to the sphere's boundary integrated (claim 14: thicknesses approximated) | A bitmask sets sectors by angle, and A only leaves samples out: neither integrates distances to a sphere's boundary; on a plain reading, not met (*read*) |
| US 2014/0098096 A1, deinterleaved depth for AO (Bavoil) | NVIDIA | abandoned 2016, never granted | — | free (*read*) |
| CN 102592305 A, depth-peeling layers for SSAO | Zhejiang University | deemed withdrawn 2014 | — | free (*read*) |
| US 5,720,020 A, refraction from back and front faces | IBM | lapsed 2006 | — | free (*read*) |
| US 7,538,766 B2, "Pre-computed shadow fields" | Microsoft | filed 2005-06-08, no term adjustment | Fields round an occluder, read at receivers, for soft shadows | past its 20 years (expired by 2025-06-08 at the latest; *search-recorded*): H is free of it |
| US 9,111,393 B2, "sampling a hierarchical depth map" (McGuire, Luebke, Mara) | NVIDIA | US, filed 2012-11-26; DE (B4 2024), TW, CN (withdrawn); 8th-year fee paid 2023; active, adjusted expiry 2033-10-26 (2027-08-18 if the 12th-year fee goes unpaid) | A depth map of two levels or more; a sample's value read from the level given by log₂ of its screen distance from the target pixel over a "screen-space radius increment"; an ambient obscurance map from it (claims 1, 14, 17; summarised four times, the wording not read) | Not A, H or C, which neither add nor remove it. D-030 as built meets every element on a plain reading (`gtao.slang`'s level, XeGTAO's rule after SAO's): D-119 🟡, #443 (*read*, the claims as summaries) |

**Nothing found** on: a bitmask or sector occlusion with an assumed thickness (Therrien et al., and
what option C would build); GTAO and its heuristic (no patent under Activision found); deep
G-buffers or multi-layer SSAO by NVIDIA; back-face depth or a thickness buffer for screen-space
effects; a per-pixel mask or a per-material thickness that keeps objects out of the occlusion (option
A). Option A's parts (a material flag, the visibility buffer read, samples left out) are each common
practice; the nearest published idea, masking the occlusion by area, is Unreal's since 2018.

**Met on the way, not this note's subject: US 9,111,393 B2** ("System, method, and computer program
product for sampling a hierarchical depth map"; NVIDIA; McGuire, Luebke, Mara; filed 2012-11-26,
granted 2015-08-18; active by Google, expected expiry 2033-10-26; priority claimed in DE, TW and
CN). As the research agent read claim 1 (a second read of the page returned the claims only as a
summary, so the wording is not confirmed): a hierarchical depth map of at least two levels, a sample read from
a level chosen as the base-two logarithm of the sample's screen distance over a "screen space
radius increment", an ambient obscurance map made from it. That is SAO's level choice (McGuire et
al., HPG 2012), and XeGTAO's, which Forge's occlusion took as it is (`gtao.slang`,
`log2(length(offset)) − DEPTH_MIP_SAMPLING_OFFSET`, log2 of the distance over 2^3.3). It bears on
D-030 as built, not on this proposal, which neither adds nor removes it. Filed for the owner as its
own issue (#443). The alternatives there: the level from the step's index (Blender), or every sample
from the first level (as `screen_gi.slang` does).

**Since** (#443, 2026-12-13): the claims read again, as summaries (the fetch tool returns no more
than 125 characters of a page word for word), the description's equation word for word (SAO's
⌊log₂(h′/q′)⌋): every element of claims 1, 14 and 17 is met by `gtao.slang`'s level on a plain
reading, the narrower dependents (a rotated grid, a two-pass filter) are not. The proposal, with
the prior art for a counsel (Snyder and Nowrouzezahrai's height-field pyramid of 2008 the nearest),
is D-119 🟡: every sample from the first level, after a measurement of its cost and shimmer.
Measured that night on the laptop (the owner: "B, measure first"): the image and the flicker hardly
move, but `ao/gtao` costs +0.15 to +0.60 ms in near views, over the bar, so the fallback is to keep
it and ask a counsel before release (D-119; `reports/2026-12-13-depth-level/`).

**D-108's owed search** (the near light's visibility bitmask, step 4): the bitmask rows above are
that search's first pass, with the same weakness.

## 8. The options for Forge

Costs are estimates (nothing here was built); "the ratio" is §1's, between the bars against beside
against no occlusion: today 0.41, the path 0.76.

- **A. Thin geometry out of the occlusion's depth (recommended).**
  - *How:* a material flag, "thin occluder", on the kit's `METAL` and `GRILLE` rows (and the lamps'
    posts, fence bars and sign posts as they are met). The culling folds it into a cluster's flags as
    `cluster_cutouts` folds the cut-outs'. The depth chain's first level reads, per pixel, the
    visibility buffer and the visible list (two loads; the section word and the row only for a
    cluster that mixes a thin section with another) and marks a thin pixel by the sign of its
    distance, which is always positive. The coarser levels average the solid samples alone (a block
    all thin stays thin). `ao/gtao` counts a thin sample as no occluder (its side's horizon stays
    low); a thin pixel takes its own occlusion from the solid samples round it. The denoise reads
    the distance's magnitude.
  - *What it changes:* nothing where no thin material stands within the reach on the screen: the
    corners are GTAO's to the last digit (§3, A). Behind a railing the bars' patch goes and the
    slab's, the reveal's and the shutters' occlusion stays: the ratio from 0.41 to an estimated 0.7
    to 0.95 (the slab's share by the rays, and GTAO's own under-count; to be measured), against the
    path's 0.76. It no longer follows the camera: no term of it depends on where the bars fall.
  - *Cost:* two loads per pixel in `ao/depth chain`'s first level and a sign test per sample:
    estimated +0.01 to 0.03 ms on the laptop. One flag in the material rows, the kit's rows tagged.
  - *Limits:* the railing's own shade on its wall is lost (lighter than the path by up to 0.3 stop,
    where today is 0.9 stop darker). An untagged thin asset keeps the fault. On the main machine's
    traced path (reach 0.6 m) it changes only what stands within 0.6 m of a surface, where the
    bounce's rays already see the bars.
- **B. A, and a thin sample's own sectors** (a bitmask for the thin samples only, inside GTAO's
  arc). Three steps a side add almost nothing (§3: 0.98 against A's 1.00 in the slice). To get the
  bars' true share from the screen, a thin sample would have to stand for the stretch of screen it
  samples (marked at random, so that the frames average to the comb's cover), or take many more
  steps: not modelled, and noisier. More arithmetic per thin sample. Not now.
- **C. The bitmask throughout, a thickness per surface** (the paper's structure, walls infinite,
  thin materials their own thickness; the loop of `screen_gi.slang` to share). The sectors round the
  horizons (§3: a corner 0.42 → 0.39 at 3 steps, 0.16 at 8), so every image changes and the map
  check needs the owner's look. It would let the tier without rays draw its occlusion and its near
  light in one pass, as the paper intends: a larger project, for D-108's tier, not for this fault.
- **D. One thickness for everything** (the paper as published): no thickness clears the bars and
  keeps the corners (§3). Rejected.
- **E. Jimenez's horizon decay:** on every sample it lifts the corners more than the bars; on the
  full-weight samples alone it keeps the corners but barely touches the bars at three steps (§3).
  Cheap, and still the only published remedy with a production cost, but not enough here.
  Rejected.
- **F. `r.ao.thin`:** measured (D-030's amendment): the corners flat. Stays off.
- **G. Two depth layers or the back faces' depth** (real thickness without tagging): a second raster
  of the scene (`meshlet pass 1` is 2.3 to 2.5 ms in the village on the laptop, `docs/PROFILE.md`),
  and the facades' walls are single-sided quads (`modules.rs`, `wall`): their back faces are not
  there, so a facade would read thin. Rejected.
- **H. A static shade from the occluder** (§6: an occlusion decal behind each balcony, baked per
  size). The path's shade (0.76), still as the camera moves. A decal kind that scales only the
  ambient light, a bake per module size. A second step after A, if the wall behind the railings
  reads too light against the path. Built on 2026-12-22 (§12).
- **I. A shorter reach on the path without the bounce** (`r.ao.radius` 0.6, as under the bounce):
  the bars fall out of reach (the issue: 83), but every corner loses its 1.5 m shading on that path,
  which the map check guards. Rejected.

**Recommended: A, measured as below; then H only if the ratio comes out over 0.9.**

## 9. How to judge a candidate

On the laptop (the path without the traced bounce, where the fault shows), with
`reports/2026-12-13-thin-occluders/bars-runs.sh` and `bars.py masked`:

1. **The bars.** The walk (`city-plan --village 600 --time-of-day 0.75 --fixed-step
   --view=77.2,1.7,-183.9,-123.2,0 --walk=1.17,0.77 --walk-start`) at frame 60: the wall between the
   balcony's bars against the wall beside them. In the issue's terms, 63 against 83 without
   occlusion (sRGB levels, metered). In linear light (§1's regions, `--clouds 0`, an 800 × 450
   window), the ratio: today 0.41, the path 0.76. **Pass:** 0.64 or more (within 0.25 stop of the
   path, on the dark side). Over 0.90 (0.25 stop lighter than the path) is reported, and is H's
   question.
2. **It no longer follows the camera.** The same ratio at frames 40, 60 and 80 of the walk, the
   regions picked on the same stretch of wall each time (`--what` names what a pixel shows): within
   0.05 of each other. Today's spread is to be measured as the baseline before building.
3. **The corners.** `tools/map-check.sh`: the hall, the door and the room keep their corner shading.
   For A and B: no pixel changes in a view where no thin material stands, and elsewhere only behind
   thin things (the stair's balusters, if tagged); the ꟻLIP numbers in the report. For C: every view
   changes, for the owner's eye.
4. **The other hours,** as for any change to the light without the bounce (a change that fixed 18:00
   alone has broken noon and the horizon before, #421): the ratio at noon (0.5) and at the horizon
   (0.99) against the path too.
5. **The cost:** the `ao/*` zones before and after on the laptop (F1 overlay), in `docs/PROFILE.md`.
6. **The main machine:** its traced path's captures (Tier 0's sentinels) change only where a thin
   material stands within 0.6 m of a surface; named in the report.

## 10. Checked and left out

- **Not verified:** the exact wording of US 9,111,393 B2's claims (§7); how Unreal's GTAO shader uses
  `r.GTAO.ThicknessBlend` and what Lumen's short-range occlusion does (no public source); what
  Bavoil and Sainz 2009 did (talk metadata only); deep G-buffers' cost for the occlusion alone;
  Blender's pull request 114150 and the 4.2 manual page (both refused); any timing of Blender's or
  Bevy's bitmask; Mirko Salm's GT-VBAO Shadertoy, which Ottosson builds on; a Godot proposal (none
  found); the blend value of Jimenez's decay (the memo gives none).
- **Not searched properly:** patents by full text (Google Patents' search could not be run, Espacenet
  not tried); the "nothing found" rows of §7 are to be searched again before anything is built on
  them, as D-114's were.
- **Not measured:** option A itself (its ratio, 0.7 to 0.95, is an estimate); the patch's movement
  over the walk (§9, item 2: its baseline comes first); the main machine; noon and the horizon.
- **The slice model's limits:** one slice in 2-D, the bars as a comb in its plane, a constant pixel
  size of 90° over 1,920 pixels, the depth chain's coarser levels left out (every sample reads exact
  depth), the noise averaged rather than drawn frame by frame.

## 11. Blender's horizon scan, tested in the engine (2026-12-13)

The owner asked for Blender's remedy (§5) to be tested against A once A was built, and the better
one kept. **A is kept**; the horizon scan was built behind a switch, measured, and taken out again
(`reports/2026-12-13-thin-occluders/blender-horizon-scan.patch` holds it, with
`blender-runs.sh` to measure it again).

**What was built:** `bitmask_main` in `gtao.slang`, as EEVEE 4.2's horizon scan: 32 sectors per
slice, each sample covering from its front to a back 0.25 m further along the view ("Thickness
Near") and at least 45° ("Thickness Far"), samples past the reach left out (no falloff), 2 slices
and 8 steps each way, the visible sectors integrated against the cosine as GTAO's arc; positions,
normal, noise, depth levels and the final power as GTAO's. Run as Blender ships it, and with A's
mask (a railing's sample 3 cm thick, with no angular minimum). The slice model (§3) had predicted
it: its 45° minimum turns every bar into a block.

**The bars** (§9's test, the laptop, the walk; the ratio of §1, over the path's at each frame):

| | Frame 40 | Frame 60 | Frame 80 | Mean distance from the path |
|---|---|---|---|---|
| GTAO before A | 0.49 | 0.54 | 0.50 | 0.98 stop |
| **A** | 1.02 | 1.25 | 0.96 | **0.14 stop** |
| Blender as shipped | 0.28 | 0.33 | 0.42 | 1.57 stop |
| Blender with A's mask | 0.98 | 1.07 | 0.85 | 0.12 stop |

**The corners** (the hall and the room at frame 200: a patch at a corner over a patch in the middle
of the same surface, over the same with `r.ao 0`, against the path's, in stops; Blender with and
without the mask are the same indoors, where nothing is thin):

| | A | Blender |
|---|---|---|
| The hall: the floor beside the stair's wall | −0.68 | −0.31 |
| The hall: the right wall over the floor | −0.17 | −0.35 |
| The room: the back wall over the floor | −0.17 | −1.03 |
| The room: the back wall under the ceiling | −0.13 | −0.45 |
| The room: the floor before the back wall | −0.14 | −0.72 |
| **Mean distance** | **0.26** | **0.57** |

**The rest:**
- **The map check** against A: every view changes, the rooms most (ꟻLIP mean: the hall 0.131, the
  door 0.152, the room 0.137, the landing 0.132, the way in 0.162; the street views 0.05 to 0.11),
  where A changed the hall, the door and the room by 0 to 2 pixels. Its two slices leave a grain
  on the walls and floors that the denoise and DLSS do not take out
  (`reports/2026-12-13-thin-occluders/blender-hall.png`).
- **The cost**, the `ao/*` zones together on the laptop at 1000 × 563: A 0.32 to 0.33 ms (the hall
  0.31), Blender 0.70 to 0.73 (the hall 0.75), 0.74 with the mask.

**So:** as shipped, the horizon scan darkens the bars more than GTAO ever did. With A's mask it
matches A on the bars, but it darkens corners well past the path, changes every image, adds grain
and costs 0.4 ms more. A stays. One thing the test shows beyond the bars: the path barely darkens a
room's corners at all, and A (GTAO) still darkens some of them by up to 0.7 stop. That is the
occlusion's level against the path in general, a question of its own, not this one (measured on
2026-12-22 over nine patches indoors and out, and left as it is: D-121).
Pictures: `reports/2026-12-13-thin-occluders/blender-bars.png`, `blender-hall.png`.

## 12. H built: the railing's shade as a decal (2026-12-22)

D-117 has the record; `reports/2026-12-22-railing-shade/` the figures. What the building taught
about judging it:
- **§9's ratio cannot judge H.** It divides the wall between the bars by the wall beside the
  balcony's end, and the side railing stands by that second region: the path darkens it too
  (0.84 to 0.89 of its unoccluded level), and so does the baked shade (0.82 to 0.84). The ratio
  stayed at 0.92 to 0.95 while both regions moved towards the path. Each region over the wall
  above the railing, over the same with `r.ao 0`, is the measure that holds (`over442.py`).
- **The regions are a frame's.** They were read on a 1000 × 563 frame (an 800 × 450 window at the
  laptop's 125 % then). At 800 × 450 the bars blur into the gaps and the path's own ratio reads
  1.02: run the walk at 1000 × 563 (`rs.sh`).
- **An occluder's shade goes after the occlusion's multi-bounce fit** (Jimenez et al. 2016).
  The fit gives back the light a crevice's own surfaces return, by the receiver's albedo. Laid
  on the occlusion's value before it, a railing's 30 % shade on a light wall came out as 8 %.
- **A slot can hold two things.** The tier without rays passes the screen's near light where
  the traced bounce's image goes; "the bounce is traced" is that image with rays in the frame.
- **Where it still differs:** through the bars the wall stays 0.10 to 0.31 stop lighter than the
  path. The bake weighs every direction by its cosine alone; where the wall's light comes from
  was not looked into.
