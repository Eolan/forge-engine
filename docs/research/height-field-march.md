# A march against a height field that cannot miss

For #476 and D-124 (2026-12-29). Without rays, the light the sky leaves a surface is gathered by
marching a few directions a pixel against the heights seen from above (D-108, step 6; D-123). A
direction takes 24 steps out to 256 m, each 1.3 times the last: past 60 m a step is longer than a
house, and one sample of it misses what stands there. This note looks at marches that cannot miss,
at ways to do without a march, at who ships a top-down height map for sky light, and at the patents
near each.

How each source was read is marked: **read** (the paper's or the page's own text), **summary** (a
page read through a fetch tool's answer), **snippet** (a search result only). The reading was done by
one research pass on 2026-12-29; two patent pages were read a second time.

## What Forge measures

The village at 600 m, without rays, RTX 5060 Laptop, 800 x 450, linear captures at one exposure. The
sky's light alone (`r.gi.heights_reflectance 0`, `r.gi.heights_wall_reflectance 0`) against the path
with nothing a ray meets sending light on, as the steps grow (a temporary factor on the count):

| The sky alone at 15:00, cd/m² | 24 steps | 48 | 96 | 192 | 384 | The path |
|---|---|---|---|---|---|---|
| The garden's tree: the lawn in shade | 514 | 456 | 431 | 420 | 417 | 291 |
| The garden's tree: the wall beside it | 502 | 432 | 402 | 390 | 386 | 360 |
| The wood's shade: the lawn | 510 | 472 | 458 | 451 | 447 | 400 |
| The wood's shade: the paving | 1,258 | 1,168 | 1,127 | 1,109 | 1,098 | 969 |
| A house front in shade | 1,071 | 1,009 | 989 | 975 | 967 | 858 |
| The paving before it | 1,324 | 1,233 | 1,177 | 1,155 | 1,145 | 1,088 |
| The march and its filter, ms | 0.39 | 0.61 | 0.96 | 1.56 | 2.79 | |

- **A march that cannot miss ends where 384 steps do:** 1.05 to 1.13 times the path's sky near
  buildings and trees, where 24 steps give 1.22 to 1.30. It closes a half to two thirds of the gap.
- **What it leaves** (1.43 on the garden's lawn) is not the march's: what the levels do not hold or
  hold loosely (a thin crown's leaves, a trunk, a hedge).
- **More steps are no way there:** each halving of what is left doubles the pass.

The whole frame over six views at three hours (D-123's sixteen view-hours, the sum of the views'
errors in stops against the path):

| | 15:00 | Noon | Low sun | In all |
|---|---|---|---|---|
| 24 steps, as built | 1.601 | 1.133 | 1.768 | 4.502 |
| 48 steps | 1.614 | 1.164 | 1.492 | 4.270 |
| 192 steps | 1.644 | 1.193 | 1.358 | 4.195 |
| 192 steps, the one reflectance at 0.4 | 1.554 | 0.992 | 1.660 | 4.206 |
| 192 steps, at 0.5 | 1.645 | 1.040 | 1.998 | 4.683 |

- **The low sun gains a quarter** (the views' medians 1.09 to 1.24 times the path's become 1.00
  to 1.11).
- **The day loses a little:** open views that stood at 0.90 to 0.93 of the path's go to 0.87 to
  0.90. Their sky was right already; what they lack is bounced light, which the leak made up for.
- **A higher reflectance gives the day back and takes the low sun again:** a blocked direction's
  face is given the open sky's light on it, and at a low sun that is far more than the face has.

## Marches that cannot miss

| Technique | How | What it builds, and to rebuild a tile | Reads a ray | Weak at |
|---|---|---|---|---|
| **Maximum mipmaps** (Tevs, Ihrke, Seidel, I3D 2008, [doi](https://doi.org/10.1145/1342250.1342279), not readable; read through Dick, Krüger, Westermann, "GPU Ray-Casting for Scalable Terrain Rendering", Eurographics 2009, [PDF](https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/2009/GPU_Ray-Casting/EG09AreasTerrain.pdf), **read**) | Each pyramid texel is the highest of the four under it. A ray that passes over a texel's box passes over all under it: it crosses to the cell's edge and goes up a level; one that does not goes down a level; at the finest level that is the hit. An ascending ray is tested by its height where it enters the cell, a descending one where it leaves | The pyramid: a third more memory, built on the GPU when a tile comes into view. For a 256 x 256 tile, 21,800 texels over its eight levels | At most about 50 for nearly all rays over 512 x 512 tiles of a 1 m surface model with buildings and trees, against up to 1,024 texel by texel; 5 times faster overall | Grazing rays cross many cells; the crossed coordinate must be set on the edge exactly, or the loop never ends; the bound holds for heights read unfiltered |
| **Pyramidal displacement mapping** (Oh, Ki, Lee 2006, [PDF](https://faculty.digipen.edu/~gherron/references/References/SurfaceDetail/Pyramidal-Displacement-Mapping.pdf), **read**; Ki and Oh 2007, [PDF](https://faculty.digipen.edu/~gherron/references/References/SurfaceDetail/KiH-TA07-IPDM.pdf), **read**) | The same pyramid, walked from its top; a ray never leaves the node it is in without crossing its edge by a small offset | 2.3 ms on a 2006 CPU, 1.8 ms for 256 x 256 with its upload | Near the logarithm of the size at best; frame rates nearly the same from 256² to 2048² | Grazing angles; bilinear heights need a refinement |
| **Quadtree displacement mapping** (Drobot, GPU Pro 1, 2010; chapter not readable) | The same quadtree in the mip chain, with a level cap by distance, and soft shadows and occlusion from the same structure (from memory of the chapter: unverified) | As above | Not found | Not found |
| **Cone step mapping** (Dummer 2006, [PDF](https://faculty.digipen.edu/~gherron/references/References/SurfaceDetail/ConeStepMapping.pdf), **read**) and **relaxed cone stepping** (Policarpo and Oliveira, GPU Gems 3 ch. 18, [page](https://developer.nvidia.com/gpugems/gpugems3/part-iii-rendering/chapter-18-relaxed-cone-stepping-relief-mapping), **summary**) | Each texel keeps the widest cone over it that cuts nothing; a ray jumps to the cone's surface | Every texel against every other, offline; a changed tile changes the cones of every texel within reach | 10 to 20 cone steps, then a few binary ones | Near-level rays; the rebuild is not a tile's |
| **A depth pyramid on the screen** (Uludag, GPU Pro 5, 2014, not online; read through [Sugu Lee's write-up](https://sugulee.wordpress.com/2021/01/19/screen-space-reflections-implementation-and-optimization-part-2-hi-z-tracing-method/), **summary**, and AMD's [FidelityFX SSSR](https://gpuopen.com/manuals/fidelityfx_sdk/techniques/stochastic-screen-space-reflections/), **summary**) | The same walk on the camera's depth: finer where the ray stays in the cell's free depth, coarser where it leaves the cell | A depth pyramid a frame | Most rays end after about 20 lookups (AMD's sample notes, **snippet**); at 100 iterations it looks as a linear march at 1,000 | Sampling on a cell's edge, rays that run sideways, float precision |
| **A texel-by-texel line** (McGuire and Mara, JCGT 2014, [PDF](https://jcgt.org/published/0003/04/04/paper.pdf), **read**) | Each sample is next to the last | Nothing | 256 m at 25 cm is about 1,024 texels | The count |

Nearest to this problem: Jung, Schrempp, Son and others 2020 ([page](https://ar5iv.labs.arxiv.org/html/2005.06671),
**summary**) find the share of a light a terrain hides, not a first hit, going down five levels of a
maximum pyramid with up to three texels a level, 15 to 18 reads: 5.4 ms a frame at 1920 x 1080 on a
GTX 970M where 100 even steps take 18.2. Cornel, Horváth and Waser 2022
([page](https://ar5iv.labs.arxiv.org/html/2201.10887), **summary**) cast one ray a pixel against
maximum pyramids of 1024² cascades in a compute shader: 2.8 to 5.1 ms at 1920 x 1080 on a GTX 1080.

## Sky light over a height field without a march

| Technique | Gives | Fits a field round the camera, redrawn a tile at a time? |
|---|---|---|
| **Horizon mapping** (Max 1988, [Wikipedia](https://en.wikipedia.org/wiki/Horizon_mapping), **snippet**) | Per texel, the horizon's height in a few directions | No: a texel's horizon hangs on everything within range |
| **Snyder and Nowrouzezahrai 2008**, "Fast Soft Self-Shadowing on Dynamic Height Fields" ([PDF](https://www.microsoft.com/en-us/research/wp-content/uploads/2017/01/hfvisib.pdf), **read**) | A horizon angle per point and direction, from one sample a level of a prefiltered pyramid at a distance tied to the level. 1024² with 16 directions: 2.5 frames a second on an 8800 Ultra | It is the present march with a filtered level a step: an average, so softer, not sure |
| **Timonen and Westerholm 2010**, "Scalable Height Field Self-Shadowing" ([handle](https://diglib.eg.org/handle/10.2312/CGF.v29i2pp723-731), **snippet**) | The exact horizon in a set of directions, by sweeping lines across the field: time linear in its size times the directions; 23 frames a second for 1024² with 64 directions on a GTX 280 | No: whole-field sweeps |
| **Line-sweep ambient obscurance** (Timonen 2013, [doi](https://doi.org/10.1111/cgf.12155), **snippet**) | The same sweep on the depth buffer: an occlusion a pixel | On the screen only |

All of these give the light of points on the field's top. A wall, and the ground under a roof or a
crown, are not on it: half of what Forge marches for.

## Who ships a top-down height map for sky light

- **Assassin's Creed III and IV, "World Ambient Occlusion"** ([deck mirror](https://api.sambuz.com/doc/assassin-s-creed-4-black-flag-ppt-presentation-541266), **summary**): the scene's depth from above, blurred 7 x 7, read as an occluder's height offset by the surface's normal; on the sky's ambient light alone.
- **CRYENGINE 3.8.4 and Lumberyard, Height Map AO** ([docs](https://www.cryengine.com/docs/static/engines/cryengine-3/categories/1114113/pages/21890652), **summary**): occlusion against a height map of the scene, at quarter resolution; how it samples is not written.
- **Unreal Engine 4's distance-field occlusion** ([PDF](https://advances.realtimerendering.com/s2015/DynamicOcclusionWithSignedDistanceFields.pdf), **read**): the terrain enters as a height field, by an approximate cone test in a pass of its own.
- **Frameranger** (a demo; [page](https://directtovideo.wordpress.com/2010/01/15/ambient-occlusion-in-frameranger/), **summary**): a city flattened to a height map, 5 to 10 rays a pixel of about 8 steps.

None describes a march that cannot miss over a city's heights. Dick's terrain ray caster is the
nearest.

## Patents

As Google Patents shows them on 2026-12-29 (its dates are its own estimates), United States only;
families elsewhere were not searched. The claims are paraphrased from the pages, some through a
summary: none of this is a legal reading. The pass could not run Google Patents' own search and went
by worded web searches, so "none found" is not a clearance.

| Number | Holder | Status, expiry | What its first independent claim asks for | Bearing |
|---|---|---|---|---|
| [US 8,436,855 B1](https://patents.google.com/patent/US8436855B1/en), "Efficient illumination of large three dimensional environments" (priority 2007-02-19) | Aechelon Technology | **Active, to 2031-12-07** | In a visual simulation: an illumination map made from a raster elevation map for an area of interest and applied to the objects there; when the area changes, at least a part of the map made again (read twice, the claim through a summary) | **To read in full before more is built here.** The tier's heights are a raster elevation map of the ground round the camera, redrawn in part as it moves; what is gathered from them is a light image of the screen, made again every frame. Whether that is the claim's illumination map is not for this note to say. A light map kept over the ground, top-down, would read closer still: none is proposed. Filed as #477 |
| [US 8,379,021 B1](https://patents.google.com/patent/US8379021B1/en), "System and methods for rendering height-field images with hard and soft shadows" (priority 2008-01-30) | Adobe | **Active, to 2031-08-23** | From a place on a surface, the point of greatest elevation (the largest angle to the horizon), the light that reaches the place, and a height-field image shadowed from the two (its claims 16, 27 and 38 read; claim 1 not) | The horizon methods above. A march that asks of each direction whether it is blocked finds no such point. Not taken |
| [US 9,111,393 B2](https://patents.google.com/patent/US9111393B2/en), "Sampling a hierarchical depth map" | NVIDIA | **Active, to 2033-10-26** | A depth hierarchy, each sample read from the level the base-two logarithm of its distance on the screen picks, an ambient obscurance map from them | D-119's patent. A march that reads a pyramid at a level picked by a step's length is that pattern over a height field (Snyder 2008 published it four years before, on height fields). **Not proposed.** The walk down a maximum pyramid picks its levels by what the ray meets |
| [US 8,878,849 B2](https://patents.google.com/patent/US8878849B2/en), "Horizon split ambient occlusion" | NVIDIA | Active, to 2032-02-02 | On the camera's depth: horizon heights round a point, a horizon term and a normal term | The screen's occlusion, not this |
| [US 11,908,063 B2](https://patents.google.com/patent/US11908063B2/en) and its continuation [US 12,626,446 B2](https://patents.google.com/patent/US12626446B2/en), "Displacement-centric acceleration for ray tracing" | Adobe | Active, to 2042-02-02 | A polygon mesh with a displacement map, a sure bound a polygon, finer bounds in turn; the continuation, a structure of the least and greatest displacements | A height field of the world has no base mesh, and the walk down a maximum pyramid over terrain was published in 1993 (Cohen and Shaked), 2006, 2008 and 2009 |
| [US 10,621,774 B2](https://patents.google.com/patent/US10621774B2/en), [10,796,474](https://patents.google.com/patent/US10796474B2/en), [10,818,079](https://patents.google.com/patent/US10818079B2/en), "Systems and methods for rendering reflections" | Electronic Arts | Active, to 2038 | Reflections: rays by roughness, a march then traced rays, reuse across pixels and frames. No depth hierarchy in a first claim | Not this |

Past their term: Loral's cone stepping on terrain (US 5,355,442, 2012), Evans and Sutherland's direct
rendering of height fields (US 5,579,456, 2013), Apple's hierarchical z-buffer (US 5,579,455, 2013),
the University of North Carolina's relief textures (US 6,424,351, 2019), Microsoft's interactive
horizon mapping (US 7,102,647, 7,126,602, 7,170,527, by 2023).

**For the walk down a maximum pyramid over a height field, no patent was found** (three worded
searches), and it has been published since 1993. Not looked into: the line sweep's inventor's other
patents, Disney's US 9,280,848 and US 12,263,404 (a game's sky visibility light maps), which no
option here goes near.

## What fits Forge

**The walk down a maximum pyramid.** It is the one that cannot miss, rebuilds with a tile, and has
published counts within what the pass spends now. Forge has the first piece: since D-123 each drawn
tile's highest point is kept (`gi/height tops`), the pyramid's top.

- **The pyramids:** for each of the two levels, the highest of each 2 x 2 down from 1024 x 1024 to a
  texel a tile, made again for a drawn tile (21,800 texels); for the closed crowns, their highest
  top and their lowest underside the same way, so that a ray under a canopy passes without going to
  the finest level. About 17 MiB.
- **The walk:** a direction going up is tested by its height where it enters a cell; over the
  cell's highest it crosses to the edge and goes up a level, else it goes down; at the finest level
  it is blocked, or in a crown, where it loses what its length there stops. Its count capped, and
  the walk stopped where a cell is finer than the direction's own width.
- **What it cannot do:** better than the levels. 1.05 to 1.13 times the path's sky is where it
  ends, and the day's open views go a little darker until the bounce is right.

**Not these:** cone maps (their rebuild is not a tile's); the horizon sweeps (the top's points only,
whole-field passes, and Adobe's and Aechelon's patents to ask about first); a texel-by-texel line
(a thousand reads); a pyramid read at a level picked by the step's length (the same cost as now and
nothing missed, but too little sky in its place, and NVIDIA's US 9,111,393 to ask about first).

## Sources not readable

Tevs' paper (its host refused, the copy too large), Drobot's chapter and slides, Timonen's papers
and thesis, the Lumen deck, GDC Vault. Their own counts and timings are missing above.
