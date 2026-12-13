# Forge — Roadmap

Systems are built in the order below, each closed by a demo with numbers (`docs/demos/`),
tests, and decisions (`DECISIONS.md`). Phases overlap where crates are independent; nothing
in a later phase may be started before the decision it depends on is accepted.

## Checkpoint 1 — 2026-09-24

Delivered: research files for task systems, GPU geometry, large worlds, lighting (+ the
files still being written: physics, netcode, audio, vegetation/materials, animation, memory);
`forge-core`, `forge-task` (measured), `forge-gpu`, `forge-geom`; demos `task-bench` and
`meshlets` (127 M-triangle scene, two-pass occlusion, 1.1 ms GPU, pixel-identical to brute
force); `tools/imgdiff`; ARCHITECTURE, DECISIONS, this roadmap.

**Decisions taken 2026-09-24:** the owner accepted D-006 to D-014, D-018 and D-019 as
recommended (details in `DECISIONS.md`); D-008 ships with hardware ray tracing required for
players. D-019 came with a wider brief — Earth-like planets with biomes, biome and weather
transitions and ecosystems — which queues a planetary-environment research file. The table
below is kept as the record of what was asked:

| Decision | Recommendation | Blocks |
|---|---|---|
| D-006 ECS | `bevy_ecs` storage + Forge executor | simulation, netcode |
| D-007 material record | the unified row as specified | physics, audio, rendering, weather |
| D-008 RT policy | hardware RT required for players, raster tier for tools only | lighting phase scope |
| D-009 physics engine | see physics-fluids.md (Jolt expected; box3d tracked) | physics, animation |
| D-010 transport | see netcode.md (QUIC datagrams expected) | netcode |
| D-011 audio stack | see audio.md | audio |
| D-013 vegetation ladder | mesh → cards → octahedral → voxel aggregate → canopy | forest demo |

## Checkpoint 2 — 2026-09-25: the order of work

Phase 1 is delivered except the leftovers below. Its numbers are in `docs/PROFILE.md` and
the demo pages. A session starts from the top of this list: one issue, verified with the
batch in `docs/PROCESS.md`.

**The owner's picks (2026-09-25), in order:**
1. #74, the verification batch in the repository ✅ (`tools/captures.sh`, `compare.sh`,
   `validate.sh`, `timings.sh`).
2. #38, a hierarchy over instances ✅ (cells of 64 instances and a sorted table: the city's
   instance culls 0.40 → 0.14 ms). Its third idea, pass 2 over pass 1's rejects only, is
   #92.
3. #75, a perceptual metric: ꟻLIP in `imgdiff` ✅ (it matches NVIDIA's tool; thresholds
   in D-017, accepted 2026-09-26 with a margin for isolated pixels).
4. #76, ACES 2.0's output transform as a fourth tone curve ✅ (a baked table within 1–2
   levels of the per-pixel transform on real frames).
5. #77, async compute and transfer queues in the render graph ✅ (the city's sky tables and
   probe update on the compute queue, its streaming copies on the transfer queue: 2.36 →
   2.25 ms). #78 (transient buffers, parallel recording) follows once CPU recording shows in
   the overlay. More overlap (#95, double-buffered probe atlases and sky tables) was measured
   on 2026-09-30 and gains nothing on the 5070 Ti (patch in `reports/2026-09-30-95/`). Its
   leftover ✅ (#104, 2026-10-02): the frames after a streaming copy no longer wait for it
   again, one graphics batch fewer (the flight's submit 0.16 → 0.15 ms of CPU).
6. #92, the second cluster cull over the first one's rejects only ✅ (pass 1 lists what the
   previous pyramid hid: the city's cluster cull 2 0.28 → 0.03 ms, its frame 2.16 → 1.96 ms,
   the ballad 1.40 → 1.31 ms, every view faster).

The owner confirmed this order on 2026-09-25, and the direction: grow the demos toward the
games rather than rebuild a game now. **All six were done the same day.** Where the demos
stand: the city's flight at 1440p takes 3.38 ms of GPU with everything on (p99 frame 3.8 ms,
against the 8.33 ms of 120 fps), its south view 1.96 ms at 1600 × 900; the ballad 1.31 ms at
1600 × 900 and 2.67 ms at 1440p.

**Phase 1's leftovers:** #78 (transient buffers, parallel recording of pass bodies; researched
2026-09-26, `docs/research/render-graph-next.md`: transient buffers through the existing
lifetime heap with a poison mode for the device-address hazard first; parallel recording only
past a measured gate, since recording is 0.1 ms of the frame today). Transient buffers ✅
(2026-10-02, `FORGE_GRAPH_POISON=1`): the culls' work lists, status words, visible-cluster
lists and rejects, the city's work buffers and transient heap 189.6 → 106.7 MiB. The CPU
zones ✅: recording 0.12 ms in the city, under the 0.5 ms gate, so parallel recording stays
unbuilt (#124). Then #94 (an
HDR display output; researched 2026-09-26, `docs/research/hdr-output.md`: the swapchain pair
to enable, the OS white level to read, ACES 2.0's presets as a rebake, paper white as the one
real decision, everything but the present verifiable on an SDR monitor). Built 2026-10-02,
the owner having picked the Academy's look for paper white: HDR10 and scRGB on the display
when Windows shows it in HDR, an off-screen HDR10 mode previewed and captured on any monitor,
ACES 2.0's 500–4000-nit presets as tables, F2/F3/F4 (`docs/demos/asteroids.md`, "HDR
output"; 0.01 ms in the resolve at 1440p). The present waits for "Use HDR" on the owner's
monitor. The calibration pages and MaxCLL and MaxFALL from the frame ✅ (#125: F5, peak, black
and paper white, saved per monitor). HDR-ꟻLIP for the HDR captures ✅ (#126: it matches
NVIDIA's tool; class 2's HDR thresholds in D-017's second amendment, accepted 2026-10-02).
Then #39 (the RTX 3080 run, which can also retry #95's double buffer).

**Done since Checkpoint 2:**
- #79, moving geometry (2026-10-02, closing #69): the movers' instances, cells and motion
  vectors, their own acceleration structure, and ships through the ballad's belt.
- Phase 2's island in `city-blocks --island 7`: the ground at 2 m, the sea, the rivers, the
  lakes, the underwater view, objects in the water and splashes. The owner judged its look and
  its rivers on 2026-10-02 (#112 closed), with the 4 m flanks as they are.

**Proposed next, for the owner to pick** (recommended first):
- **The `island` demo of its own** ✅ (#96's step 3, the owner's pick of 2026-10-02):
  `cargo run -p island`, four golden shots at four times of day (`--shot`, in the batch), a
  70 s tour (`--tour`), the sun held at a time of day (`--time-of-day`). It shares
  `city-blocks`' renderer as a library, so `city-blocks --island SEED` draws the same. The
  planet variant (orbit-to-ground, researched in `docs/research/planet-terrain.md`) is its
  second step.
- **The planet** (D-056, the owner's pick of 2026-10-09, ahead of the network and sound): a
  `planet` demo of its own. The planet has Earth's radius and is made of cube-sphere tiles of
  cluster DAGs. The island joins it afterwards. Step 1: #220.
  - **Its first part ✅** (2026-10-10, `docs/demos/planet.md`):
    - the Earth from NOAA's elevation and the Moon from NASA's, with noise under them (the
      owner's go to download them);
    - a fixed cut of tiles around the target;
    - a descent from orbit to Èze, and to Tycho on the Moon;
    - 0.8–0.95 ms a frame.
  - **After the owner's review ✅** (2026-10-10): the Blue Marble, a sea mask, the real stars, the
    Moon and the Earth in each other's sky, and a tour of both.
  - **The tiles follow the camera ✅** (2026-10-10): a new cut built on a worker as the camera
    flies, its scene swapped in; each swap checked with ꟻLIP (`--check-swaps`).
  - **A normal map per tile ✅** (2026-10-10): the swaps' patches mostly gone, the Alps' ridges
    from orbit.
  - **The tour's region at 90 m ✅** (2026-10-10, the owner's go): the Copernicus DEM GLO-90 over
    the Alps, the Côte d'Azur and Corsica, read over ETOPO.
  - **The scene takes and frees tiles in place ✅** (2026-10-10): a new cut's tiles added and
    the old ones removed by a worker's edit, ready in about 11 ms rather than 0.4 s for a whole
    scene; the longest frame between changes 2.4 ms on average, against 9.4.
  - **The swap rule ✅** (2026-10-10): a cell split where a split would show (its samples over
    2.5 px apart on ground rough enough, or its children's height over a pixel): the same tiles
    on rough ground, fewer over the sea. The pops it leaves come from the children's finer
    normal maps.
  - **The haze at half the air's density ✅** (2026-10-10, the owner's "light fog" near the
    ground): the air between the camera and the ground counts half; the sky is unchanged.
  - **Faster new tiles ✅** (2026-10-10, the owner's "go on with tiles cooked in milliseconds"):
    a new fine tile waits 0.09 s rather than 0.46 (0.27 s of one core). The caches no longer
    scan their directories at every store; the normal maps skip the samples no texel reads; the
    noise's seeds are kept; the DAG's first level is cut into the grid's cells; the heights and
    the DAG's groups are spread over the threads. The planet's colour map decodes in 1 s rather
    than 4.3. A DAG template shared by every tile, measured, lost the tiles' ridges and was set
    aside. Then 0.055 s (0.18 s of one core): the DAG's clusters' bounds on the threads, the
    whole map's noise left out inside a region, the noise's corners hashed together; the first
    start's 378 tiles cook in 10.9 s rather than 14–16.
  - **The normal maps on the GPU ✅** (D-058's step 1, 2026-10-10, the owner's go): 0.21 ms of the GPU
    a map rather than 50 ms of a core; within one 8-bit level of the CPU's; a cold tour's cuts wait
    0.40 s rather than 0.66–0.77.
  - **The heights in integers ✅** (D-058's step 2 and D-016's amendment, the owner's go): the same
    bits on the CPU, the RTX 5070 Ti and the AMD iGPU, within 0.06 mm of the floats.
  - **The tiles' meshes from the GPU's heights ✅:** a cold tour's cuts wait 0.39 s rather than 0.48.
  - **One level a tile, measured (D-058's step 3):** cooked in 9 ms rather than 37, but the
    frames drew 12–100 times the triangles (1.2–2.5 ms rather than 0.9–1.2): the DAG stays, 35 ms
    of a new tile's 45 waited. The children sharing their parent's samples, a DAG template and
    the coarser levels made from the grid (16 ms rather than 37, but 5–20 % more GPU frame) were
    measured and set aside too. A longer blend over a split (the parent dithered into its
    children) if a view shows it: no frame of a change jumps over 0.13 today.
- **More of stage 6's materials,** biomes as rules (D-041). The beach types ✅ (#128,
  2026-10-02): shingle on the headlands and under steep land, pale sand in the bays and by
  the rivers' mouths (black sand left out: the island's hard rock is no basalt, the owner's
  call). The rock types ✅ (#129, D-042, the owner's pick): a granite core, a limestone coast
  with karst on its dry slopes. The boulders by the rocks ✅ (#130): fewer, of the island's own
  granite and limestone in shapes of their own, where rocks gather (talus, crests, karst); their
  LOD keeping their shading (#131); in the rivers, rounded cobbles (#132), then chunks the
  water broke and wore, mostly pebbles (#133). The granite's grus ✅ (#135): aprons of coarse
  sand round its outcrops and tors.
- **Phase 3's start** (the owner's go of 2026-10-02, the plan in "Phase 3" below): Jolt
  bound in `forge-physics` and `physics-lab`'s first scene ✅ (#136): the same hash on Windows
  and Linux and at any thread count, 496 bodies in 0.56 ms a tick. The fixed tick, recordings
  and a server with predicting clients ✅ (#137, `forge-sim`): a recorded session replays to
  every digest, and over a 100 ms link losing 2 % a client predicts 96 snapshots in 99 to the
  bit. Things float on the sea we render ✅ (#138, `--lab sea`): the GPU's waves on the CPU each
  tick, buoyancy by submerged triangles, a boat modelled in Blender read through glTF and driven
  by its outboard. The island's barrels afloat ✅ (#177, 2026-10-08): Jolt bodies on the
  rivers' current, the lakes and the sea, stopped by the ground's height fields, 1.1 ms a tick
  for 1 000, with logs and crates among them. Walking ✅ (#139, `--lab walk`): a
  character up stairs, stopped by steep ramps, carried by a platform, shoving crates. A car ✅
  (#140, `--lab drive`): Jolt's wheeled vehicle, a Blender model, a ramp, a slalom and a wall of
  crates. An aeroplane ✅ (#141, `--lab fly`): lift and drag on each flying surface, a take-off
  from a runway and turns over a 40 km field. A brick wall and a column broken ✅
  (#142, `--lab break`): 912 joints of mortar that break on load or strain, a wrecking ball, a
  concrete column cut into Voronoi pieces ahead of time. Creatures as powered ragdolls ✅
  (#143, `--lab creatures`): a mannequin and a dog from Blender, jointed puppets whose motors
  drive moving poses, shoved by balls, limp on command. A dam break ✅ (#144, `--lab flood`):
  the authoritative shallow-water model on the CPU, drawn as fresh water, carrying crates,
  barrels and logs. A dam break in a glass tank ✅ (#156, D-044, `--lab tank` and
  `--lab tank-bench`): the GPU's particle liquid, 590 000 particles on a 1.25 cm grid, drawn
  through the glass, settling 1 mm off its level. The GPU's shallow-water layer over the flood and its splashes ✅ (#162). Step 7's skinned
  creatures ✅ (#165, with Phase 7's first step): `forge-anim`, the in-house clip runtime
  (D-012's amendment); the skin pass and refitted BLASes; the mannequin and the dog bend at
  their joints in `--lab creatures`. Their clips through the motors ✅ (#167, 2026-10-08: idle and
  walk, inertialized switches, a blend space; the dogs walk circles; packed clips, two-bone IK
  and look-at). The slime as a soft body ✅ (#179, 2026-10-08: it hops before the dogs), the tropical
  island's slime in jelly seen through, four flavours, its gait and its tinted shadow ✅ (#180, D-051).
  Their feet on uneven ground ✅ (#167, `--lab course`: steps and a ramp, the dogs guided by root
  motion; the walk's crabwise frames and moonwalking clip set right). Their foot-down events ✅
  (#167: where, when, the slope, the material and the pressure of each paw's footfall, a print
  drawn at each). A flyer ✅ (#184, `--lab flyer`: gulls on their wings' lift, beating to climb
  and gliding). The night sky is built as D-046's answers ask (#164).
- **Phase 4's sky:** clouds in the Nubis style and a night sky (the owner's inbox asks for
  clouds like Ace Combat 8's or Flight Simulator 2024's). Weather stays low priority. D-034
  already settles the clouds' rendering from a camera-centred weather map. A first layer of
  cumulus ✅ (#145, on by default at 0.45 since 2026-10-03, the owner's choice; `--clouds`), their
  shadows on the ground and the water, their reflection in it where the view sees them ✅, the
  sky's light with them in it ✅ (#163); next for them: the weather map from the climate. The
  night (D-046, #164): its first step ✅ (2026-10-04): `--day` runs on through the night, the
  Moon as the key light with traced shadows (`--moon-fill` for a soft fill), its disc lit by
  phase, procedural stars, the Milky Way and airglow, the exposure held 2 stops under the eye's
  and the Purkinje blue. The real sky ✅ (the Yale catalogue's stars and the Moon's albedo
  map, `--real-sky` or **.**). Night lights wait for `dusk-town`.
- **The rivers' and the water's polish, from their issues' "left for later":**
  - standing waves on the 2–4 % rapids (#122) ✅ as shading (2026-10-04);
  - a bar and a scour hole at confluences (#119): the scour hole ✅ (2026-10-04), the bar ✅ (2026-10-07);
  - true distributaries ✅ (2026-10-07, their corners rounded 2026-10-08) and bars on the lake fans (#127), the bars if the owner
    wants them;
  - splashes landing as foam and rings (#107): the foam ✅ (2026-10-04), the rings ✅ (2026-10-07);
  - a clearer or bluer underwater look (#108): six waters to choose from (`--sea-water`, the
    sheet in `reports/2026-10-07-108/`), the owner's pick to come.

  Each is small; none blocks anything.

**Waiting:**
- #39 waits for the RTX 3080, #67 for an AMD card: set aside by the owner for now
  (2026-10-02). #28 ran on the dev machine's AMD iGPU (2026-10-09): the look-back holds there,
  and its lost device was a mesh-shader driver hang, worked around. Asteroids, the reruns and
  validation on the iGPU are left for `tools/amd-check.sh`.
- #71 closed by the owner (2026-10-02), not reported upstream.
- #70: a cheaper lookup ✅ (2026-10-04, 0.14 ms at 1440p).
- #124 stays unbuilt below its gate (recording 0.12 ms against 0.5).

**Ideas for later** (the owner's inbox, `docs/TODO.md`, filed 2026-09-25 under the milestone
"Later"):
- the space battle (#80);
- tropical-island (#81) and the shooter (#82), rebuilt on Forge;
- materials that fit each object (#83);
- the living city (#84) and its pieces:
  - layout (#85);
  - modular buildings (#86, to decide early);
  - streets and vehicles (#87);
  - seamless interiors (#88);
  - destruction (#89; the Maelstrom-like goal, #279, 2026-10-17);
  - city life (#90);
- a more organic town (#91).

Older ideas: #12, #17, #24.

## Checkpoint 3 — 2026-12-07: where it stands

A picture of `main` on this day. The decisions (`DECISIONS.md`) and the issues hold the detail; no
decision is waiting (none is 🟡).

**On `main` since 2026-10-31:**

| Theme | State |
|---|---|
| Authored worlds (D-104 to D-106) | materials that move with the clock; textures streamed by need; pieces shown by their own ranges, crossing with their stand-ins (#399, closed) |
| The tier without rays (D-108, D-111) | built to step 6 and a player's choice (`r.rays`); the first launch takes it under 8 GiB of video memory. Its light indoors and under trees is being fitted to a path's (#417, #418, #421) |
| Relief from height maps (D-107) | built, on by default for the sets that have them |
| Look (D-099 to D-103) | fog lit by lamps, a scene's own grading, distance fog, lamp channels, holograms |
| Glass (D-109) | the panes take their room's light; the panes by area and the far layer are not built |
| Rays at a hand-over (D-110) | step 1 behind `r.rays.fade`, off: no scene flags a piece, the cost and the city flight are not measured, and a piece fading by the pixel is met more often than it is drawn |

**Plants and the wood, as left on 2026-10-31:**
- **Leaves at the twigs' tips** (D-091, #379): a prototype behind `--twig-leaves`. The look was
  accepted; before it is the default it needs its far steps made from the shoots, and its cost cut
  (1.3 to 2.5 ms more in the village then). Its far steps are D-115 (✅ 2026-12-12): steps 1 and 2
  built (the rays' crowns: smaller proxies, volumes without cores; no shells, the shoots straight
  into their impostor, its cover and its sun fitted); the crossing from twice the size was
  measured and not built (the impostors show at 100 px; larger frames change nothing), so where
  it stands is the owner's to choose in flight. The shoots' own shimmer is closed (#440, D-116
  ✅: the upscaler following the jitter's cycle on the sky through an open crown; four jitter
  positions at the shown size halve it on a still camera and are the default since 2026-12-12,
  and the shoots' cut-outs grow fuller far off, a third less again and in a turn too; four times
  the lumps' still and 1.5 times in a turn are left, and the owner closed it there). Before the
  default: their cost on the ground (the main street 46.7 ms for the lumps' 32.4 on the laptop),
  a timing on the RTX 5070 Ti and the owner's walk.
- **The wood's exposure** (D-093): done, a quarter of the way.
- **The wood's light** (#381): D-114 (✅ 2026-12-11), each crown a volume of leaves for the rays,
  taken as a hit at random by a ray's chord through it (its patent search finished the same day,
  research/crowns-as-volumes.md; one live claim near it, Electronic Arts' US 10,762,695, stepped
  round by accumulating nothing through a crown; the jelly's tinted shadow met the same claim:
  #436). Step 1 built: the far shadow rays, the canopy's shadows 42 % nearer the leaf cards' on
  the approach, 0.04 to 0.7 ms. Step 2 (the probes' rays) measured on 2026-12-12 and not built:
  with the opaque proxies the leaves under the canopy are at 0.97 to 1.02 of a path's light (the
  0.78 to 0.92 of October was read against a path too bright under clouds, #422), and the
  volumes tried in their stead are further from it (`reports/2026-12-12-crown-probes/`). Step 3 (the
  bounce's rays) waits for that measure on the main machine, with NRD's bounce on.
- **A plant's scale** (#380): since 2026-12-09 the village's plants, their proxies and their
  impostors take their scale per axis (`add_instance_scaled`): each stands at its planned height.
- **The village's surroundings** (D-113, #434): the ground and the water past the plan, the
  woods as a canopy with trees on its slopes by the plan, the fields and the haze, built on
  2026-12-09 and 10; the woods' edge along their contour and the tiles ground to the rays (no dark
  dashes in the far woods) the next morning. Timed by day on 2026-12-11: 2.8 ms from the air, 1
  to 2 ms in the streets; a shading class for the far ground would save 0.9 ms at most and is not
  built (D-113). Left: the fields' parcels still meeting along the cells' sides.
- **The trunks' feet** (#425): widened, and planted on their ground since 2026-12-08 (a street's
  or a block's at the walking level, the open land's at 0), the flare above the paving, its five
  lobes on the corners of a ten-sided trunk (#433; on seven they made an uneven oval).

**The night with lamps (D-080), since:** step 2's first part built on 2026-12-12: after dark a
household lights the one or two rooms it is using, with one or two fittings each, and a house's
windows follow its rooms (the village at 21:00: 90 house lamps on, where 387 were); the street
lamps at 4 000 cd/m², 7.6 lux beneath, showing as the owner's 1.9 lux did before the exposure
floor; fabric shades on 473 of the village's 778 house lamps, their light up and down; the
open shutters closed for the night by household (90 of the village's 135 at midnight); the
night's exposure floor at EV100 +1, the owner's choice the same day; sheers behind 148 of the
village's 671 clear panes, by household, the same evening (`r.glass.sheers`); curtains drawn for
the night, by household, that night (89 of the panes at 21:00, `r.glass.curtains`; a frame-edge
leak fixed the next morning, #444). Left of step 2: shutters on the ground floors, a day look for the owner.

**Known faults of the latest commits:** the blinds seen from inside (#424), fixed the same evening.

**The checks:** every push passes the gate, 1 336 tests on this day. The day and night checks are
off since 2026-10-29, at the owner's word, so the accepted images are behind: the captures' last
set is from before the driver 621.40 (`tools/verify.sh` asks for `--rebaseline`), a milestone check
is 451 commits late, and the map check's accepted set is of 2026-10-30 on the main machine (the
laptop's, git-ignored too, was taken again on 2026-12-10). Until they are taken again,
compare a change with a build of `main` from the same day, as this checkpoint did.

## The living showcase: `asteroids` (the ballad)

A scripted flight through a dense asteroid field in space, kept alive across every phase.
It always shows the best the engine can do at that moment and carries its own profiling
(Tracy zones, GPU timestamps, on-screen statistics, `--capture` for golden images):

- Phase 0 ✅: meshlets, task/mesh shaders, two-pass occlusion, temporal anti-aliasing, a
  procedural starfield with a planet and the sun, rock and ice asteroids, thousands of
  instances of seven procedural meshes, a spline camera path, Tracy hooks. Culling is
  verified pixel-exact against brute force by the A/B harness (`--no-occlusion`,
  `--no-cone`, `--show-culled`, `imgdiff`), which found and closed two silent culling bugs.
- Phase 1: cluster LOD DAG ✅ and instance cull pass ✅ (2026-09-24: 78 M → 0.6 M
  triangles, GPU 5.5 → 0.34 ms, pixel-exact A/B), profiler overlay ✅, render graph ✅
  (2026-09-24: every pass declared, every barrier derived, transients in one heap,
  pixel-identical), the sky drawn last behind the rocks ✅ (0.33 → 0.28 ms), the
  visibility buffer ✅ (shading once per pixel in compute, 0.30 ms), physical light units
  with automatic exposure and run-time tone curves ✅ (0.31 ms), the planet under a Hillaire
  atmosphere ✅ (the limb, the terminator and the sun through the air from one integral;
  0.325 ms, 0.34 with the planet in view), DLSS through Streamline as an option next to
  TAA ✅ (U switches mode at run time; 0.60–0.77 ms, the DLSS pass itself 0.45 ms at
  1600×900), memory counters in the overlay ✅ (VRAM against the OS budget, the engine's
  allocations by category, uploads per frame; 359 MiB of a 14.9 GiB budget), the software
  rasteriser for dense clusters ✅ (issue #3: off at the ballad's 1 px LOD, where it would
  not pay; full detail 4.37 → 2.02 ms), cluster pages ✅ (issue #36: 16-byte vertices in
  128 KiB pages, 0.316 ms; streamed in city-blocks), rock and ice as rows of the material
  table, shaded by class ✅ (issue #20, D-026: 0.34 ms), bloom ✅ (issue #44: 0.387 ms), the
  sun's ray-traced shadows between the rocks and the textured rock ✅ (issue #46, D-029:
  0.444 ms), GTAO on the fill ✅ (issue #55, D-030: 0.554 ms; soft shadows opt-in, since
  TAA smears their wide penumbrae in motion), the belt's sunlit dust with shafts from the TLAS ✅
  (issue #58, D-032: 0.644 ms), translucent ice ✅ (issue #59, D-033: the sun through
  its thickness by rays, 0.694 ms), rock and ice chunks ✅ (issue #60: fractured facets from
  plane cuts, the owner's look; 0.665 ms), ice of three densities ✅ (issue #61: bubbles
  scatter the light inside it, clear to white, at no measurable cost), a denser belt ✅
  (issue #23: 10 000 chunks in 28 shapes, 0.808 ms), weathered crust around the fracture
  faces ✅ (issue #62: no measurable cost), ice blocks in shapes of their own ✅ (issue #63). LOD pops fixed ✅ (issue #65: the chunks weigh their
  normals when cooked, 4.8 times fewer pops above the floor, 1.30 ms). The rock's texture without
  repeats ✅ (issue #66: hex-tiling, 0.04 ms). ACES 2.0 as a fourth tone curve ✅ (issue #76).
  Pass 2's cluster cull over pass 1's rejects only ✅ (issue #92: 1.40 → 1.31 ms, 2.67 ms at
  1440p).
- Phase 3: physics — asteroids tumble and collide; **collisions and laser or missile damage
  break them according to their mass** (Voronoi fracture into debris, support graphs for the
  big ones), with proper impulses on every piece; issue #12 keeps the chunks' edge wear and
  their fracture on impact for the ship fight in the belt.
- Phase 4: the lighting tiers — sun with ray-traced shadows, reflections on ice and metal,
  volumetric dust and the nebula lit by the sun, path-traced reference frames.
- Phase 5–7 (the space battle, #80, may become a demo of its own): **space ships in pursuit of other ships**, firing lasers and missiles,
  destroying each other and sometimes crashing into asteroids; a second player flying
  alongside over the network; spatial audio for thrusters, impacts and explosions; ship
  animation (thruster gimbals, damage states).
- Reference look (owner's references): dense belts against a planet or a sun with a bright
  halo, volumetric light between the rocks, ice asteroids in blue, dark rock in the
  foreground with lit rims, asteroid bases carved into the big ones later on.

## Phase 0 — Foundations ✅

- `forge-core`: seeds, deterministic math, hashes, handles.
- `forge-task`: job system. Demo `task-bench`.
- `forge-gpu`: device, memory, swapchain, Slang, bindless set, pipelines, frames, commands.
- `forge-geom`: meshlets, procedural meshes. Demo `meshlets` (task/mesh shaders, HZB).
- `tools/imgdiff`, docs skeleton.

## Phase 1 — Render core (delivered 2026-09-25; leftovers in Checkpoint 2)

**First, a profiling overlay on screen (owner's request, 2026-09-24) ✅:** F1 in every demo
cycles a compact and a full view of GPU time per pass from named timestamp zones
(`Commands::mark("group/name")`) and CPU time per zone of the frame loop, each with
milliseconds and a bar as share of the frame, grouped by subject and foldable with the digit
keys, plus totals, p50/p99 and the demo's counters (`forge-app` `overlay`/`profile`; text
from a TTF atlas — JetBrains Mono by default, any font via `FORGE_OVERLAY_FONT` — with a
built-in pixel font as fallback; no UI dependency). The same zones feed Tracy's GPU timeline
under `--features profiling`. `docs/PROFILE.md` mirrors the overlay at each checkpoint with
a verdict per item on what is expensive and how to attack it.
Its memory group (issue #9) ✅ shows each heap's usage against the budget
`VK_EXT_memory_budget` reports (red past 90 %, the reserve D-018 keeps), the engine's
allocations by category, the memory outside the allocator and the upload and readback
traffic per frame.

Goal: the renderer skeleton every later system draws through.

1. `forge-app`: window, input, frame loop, capture, debug overlay (egui), shared by demos. A
   loading screen for heavy start-ups ✅ (issue #25: the CPU work on a thread, the shaders
   compiled ahead after a change, the ballad and the city behind it; a hammer striking an anvil and
   the shaders' bar, #200).
2. Render graph ✅ (2026-09-24, `forge-gpu::graph`, D-020): passes declare reads/writes,
   barriers derived, transient images aliased in one heap, deferred deletion by frame slot,
   a profiler zone per pass. Async compute and transfer queues ✅ (#77: a queue per pass,
   batches and timeline waits derived). Still to come on it: transient buffers and parallel
   recording of pass bodies (#78). (Lesson from the previous project:
   undeclared buffer uses made NVIDIA replay stale indirect arguments.)
3. Compute culling shared by both paths + `vkCmdDrawIndexedIndirectCount` fallback ✅
   (2026-09-24, issue #5): an instance cull and a cluster cull per mesh pass append the
   visible clusters in a fixed order; mesh shaders or one indexed draw per cluster draw
   them, 0 pixels apart (`--force-fallback`). Mesh path at the task path's cost, fallback
   draw about 2× (numbers in `docs/demos/meshlets.md`).
4. Cluster LOD DAG (meshoptimizer `clusterlod` through FFI), GPU LOD selection by
   screen-space error, streaming of cluster pages from disk through a GPU request buffer
   ✅ (issue #36, 2026-09-25, D-025: the culls write each page's need, the pages stream
   through a pool with residency closed upwards; `docs/demos/city-blocks.md`),
   software rasteriser for sub-pixel clusters (64-bit atomics) ✅ (issue #3, 2026-09-24:
   dense clusters of the first pass in compute, merged into the hardware's targets; auto
   when a frame holds enough of them; full detail 2× faster, `docs/demos/meshlets.md`).
   Metrics: DAG roots reached, cluster fill.
5. Visibility buffer ✅ (2026-09-24: the mesh passes write `visible cluster << 7 | triangle`
   next to the hardware depth, a compute resolve reconstructs the attributes with analytic
   barycentrics and shades once per pixel; `docs/ARCHITECTURE.md` §4). Material
   classification ✅ (issue #20, 2026-09-25, D-026: the D-007 table on the GPU, the standard
   pass listing 8×8 tiles for one dispatch per other shading class, procedural textures projected
   triplanar and sampled with the reconstructed derivatives, within 0.06 of a level of a
   fragment shader's). Material sections within a mesh ✅ (#41, D-027: a building's
   windows are glass). Terrain layers ✅ (#42, D-028: streets, sidewalks,
   plazas and rocky slopes from a layer map). The software rasteriser's
   64-bit depth|id samples are merged into it (#3).
6. HDR pipeline ✅ (2026-09-24, D-022): physical light units (the sun in lux, its disc from
   its solid angle), pre-exposed fp16 targets, histogram exposure with EV100 adaptation,
   AgX / ACES fit / Khronos PBR Neutral switchable at run time, golden captures per curve.
   Bloom ✅ (issue #44: the downsample/upsample chain of Jimenez 2014 before the tone
   curve, 0.04 ms at 900p). A perceptual golden-image metric ✅ (#75: LDR-ꟻLIP in
   `imgdiff`; HDR-ꟻLIP for the HDR captures, #126). ACES 2.0's output transform ✅ (#76: a
   fourth curve, the SDR preset through a baked 65³ table, +0.007 ms at 1440p; the per-pixel
   transform kept as the reference). An HDR display output ✅ (#94: ACES 2.0's 500–4000-nit
   presets, HDR10 and scRGB; the present on an HDR display still to see).
   Hillaire atmosphere ✅ (2026-09-24, D-023: transmittance and multiple-scattering tables
   as graph passes, the per-pixel march for planets seen from space; the planet-view table ✅
   (issue #26: two fetches instead of the march, 0.333 → 0.105 ms at 50°); the sky-view table, the aerial perspective and the sun seen from the
   ground ✅ with city-blocks, issue #43; the sky's irradiance on the shaded sides ✅, nine SH
   coefficients a frame, issue #47; its ambient occlusion by GTAO ✅, issue #48,
   D-030). TAA ✅. DLSS ✅ (2026-09-24, D-024: Streamline's interposer behind the `dlss`
   feature, TAA the default, every mode switchable at run time, the LOD error in output
   pixels).
   **Demo:** `city-blocks` — a million GPU-placed instances of twenty props with the DAG,
   120 fps at 1440p on the 5070 Ti, 60 fps on the 3080, flying at 300 m/s with streaming on.
   In steps (`docs/demos/city-blocks.md`): the renderer at a million instances ✅ (#33), the
   twenty props cooked and cached ✅ (#34), terrain and GPU placement ✅ (#35: a million instances
   in 4.96 ms), culling at scale ✅ (#37: 1.06 ms; #38: instance occlusion and cells of instances, the
   south view 2.90 → 2.26 ms with the probes; #92: pass 2 over pass 1's rejects, 2.16 →
   1.96 ms), the sky tables and probes on the async compute queue ✅ (#77: 2.36 → 2.25 ms),
   streaming ✅ (#36, D-025: 128 KiB cluster pages, the flight at 300 m/s through a 48 MiB
   pool with no holes), the flight at 1440p ✅ (#13, 2026-09-25: 1.64 ms GPU with TAA, worst
   frame 2.58 ms on the 5070 Ti; the 3080 run is #39), materials ✅ (#20: brick, plaster,
   concrete, glass, grass and rock, textured; the flight 1.79 ms).

## Phase 2 — World

Opens with #93, large-world coordinates on the GPU ✅: the city and the belt measured far from
the origin (the tooling and the predicted numbers 2026-09-25; the record in cells built on the
cloud branch and verified on the 5070 Ti 2026-09-26), D-004's amendment accepted.

**Generated content as data (D-053, accepted 2026-10-09):**
- #208: one derived-data cache, keyed by the inputs and the code ✅ (2026-10-09).
- #211: the island described in `assets/worlds/island.toml` ✅ (2026-10-09).
- #212: `forge-terrain` makes the island ✅ (2026-10-09).
- #216: the labs leave `city-blocks` for `physics-lab`, through a scene interface of the shared
  app ✅ (2026-10-09).
- #213: one `cache/` root ✅ (2026-10-09).
- #214, later: packages in `packages/<name>/`, unzipped.

1. `forge-world`: reference frames (`f64`), integer sector grid, cube-sphere and flat-grid
   partitions, cell streaming with HLOD proxies, `u64` cell ids. Started 2026-09-26 on the
   cloud branch (D-037 ✅): the frame tree with sectors of 2⁴⁰ m, the cells record the GPU
   takes (#93), both partitions with `u64` cell ids, and the streaming plan with hysteresis,
   all unit-tested; the HLOD proxies' content and the persistence of cells come with the
   terrain.
2. Terrain: lift genesis (uplift, stream-power erosion, hydrology, priority flood) and the
   cube-sphere CDLOD from the previous projects; volumetric near field (dual contouring /
   Transvoxel) for overhangs and caves; SDF bricks for edits. Started 2026-09-26 on the cloud
   branch (`forge-procgen`, `tools/genesis`, `docs/demos/island.md`): the island's mask and
   uplift, D8 drainage with the depressions carved through the basin graph, the implicit
   stream-power erosion on the job system, PNG previews; a 16 km island at 16 m in 3 s, at 4 m
   in 50 s on the cloud's four cores (23 s on the 9800X3D, the same digests); the field cooked
   into a cluster DAG and drawn by `city-blocks --island`. On the 5070 Ti the same day (#96):
   - its own ground: sand, rock by the slope over 8 m, and the rivers and lakes of stage 4
     painted in;
   - a sea floor from the coast distance, under a sea plane that stands in for the water;
   - 300 000 rocks placed by the GPU on the land (60 000 where rocks gather since #130);
   - a first view on the coast;
   - the island in the batch, the validation and the timings (1.34 ms from the coast).
   Since (2026-10-01, #106): the field smoothed by a binomial pass against the 8 m erosion's
   steps, its coast by four within 3.5 m of the sea's level, and the coast's contours, the
   rivers' channels and the lakes' shores drawn on cells of a metre; the ground cooked in 2 km
   tiles with locked borders, and drawn at 2 m with the amplification's detail
   (`--island-drawn 8` for the field's cells).
   The owner judged the look on 2026-10-02, the 4 m flanks as they are; the `island` demo of
   its own followed the same day (#96 step 3), then the beaches by type (#128,
   `--no-beach-types`), the rocks by the island's geology (#129, D-042, `--no-rock-types`) and
   the boulders by them (#130, `--no-rock-sites`). Next: more of stage 6's materials.
3. Water surface: FFT ocean far, flow-mapped rivers, shore handling. Researched 2026-09-25
   (`docs/research/water.md`, "Recommendation for Forge": the sea's FFT cascades on the compute
   queue and a forward surface pass first, then the shore from the coast distance, the rivers
   from stage 4's polylines, the lakes at their level). Started on the CPU the same night: the
   coast distance and the sea's spectrum with its inverse FFT (`forge_procgen::ocean`). On the
   GPU since D-038's acceptance (#105, `city-blocks --island 7`, the default since the owner
   judged it on 2026-10-01; `--no-water` for the stand-in): the three FFT cascades on the async
   compute queue, the clipmap surface, the island in the water through traced mirror rays, and
   its shadow on the water through traced shadow rays, and the shore: the waves damped by the
   floor's depth, trains that shoal, break
   and run up the beach, their foam, and the wet sand; then the rivers, ribbons from stage 4's
   courses with flow-mapped ripples, since the owner's look (2026-10-01) level water in channels
   carved into the island's mesh on cells of a metre, over beds of gravel, out into the sea in a
   plume at their mouths, around stones that break the water (`docs/demos/island.md`, "The sea
   on the GPU"); and the lakes, a level plane each over its flooded depression, its shore on cells
   of a metre, its water the rivers' (still but where a river runs in). D-038's build order is
   done and the water is the island's default; next, the afterwards of `docs/research/water.md`:
   the underwater view ✅ (#108: the water the camera is in, the sea's, a lake's or a river's;
   their surfaces from below with Snell's window; the water's light along the view ray; the
   waterline across the lens; the waves' caustics on the floor under the sea); objects in the
   water (#107): the rivers part around what floats in them, the flow taken relative to each
   ✅, and what moves through the lakes and the sea leaves a wake of wave particles carrying
   packets of waves on the async compute queue ✅, and splashes ✅ (ballistic spray on the
   GPU: a crown and a jet where something meets the water, drops and mist at the steps' falls,
   a bow's fringe, drips, with a reactive mask for TAA; their landing's foam and rings later). The
   owner's judgement of the rivers (2026-10-01, #112): streams rather than rivers, not yet
   natural or integrated. The research (`docs/research/rivers.md`) and D-040/D-041 (accepted
   the same day: the engines' way, features carve and paint the ground around them) set the
   work. Done: a coastal plain in the uplift (the rivers reach the sea at 1–5 % where they fell
   at 9–24 %, 19 mouths for 25, rivers up to 17 m); the water up a steep valley seen from low
   (#113); the beds drawn by the water per pixel, banks by the bend and channels shoaling into
   lakes (#114); a riparian strip of reeds and shrubs along the banks; estuaries at the mouths,
   with which #110's seam is gone; the boulders kept off the plain (#117); tributaries running
   into the rivers they join (#115); the rivers sized by D-041's regional curves with the
   owner's `k` = 3 (the widest 40 m, `--river-k`); the valleys carved into the 8 m field, a
   floor for the water, benches and floodplains on the gentler reaches (#116, `--no-valleys`);
   the steep valleys' look, rocky beds, scree and scrub on the walls with stones on the banks
   (#118); rivers meeting lakes where the lakes' water stands, mouths without a hollow, and
   deltas where they run in: the water easing flat to the lake's level, the channel widening, a
   fan of sand on the lake's floor (#120, `--no-deltas`), and sills where they run out over a
   flooded flat (#120, `--no-sills`), at the lake's level while its water shows; the
   confluences' corners rounded, in the ground and the water (#119); the steep reaches in steps
   and pools, a boulder or two on most lips, the falls white (#122, `--no-steps`). D-041's far
   water in the terrain's material was checked first and left out: the ribbons already draw the
   water at every distance, never under a coarser level of the ground, for little cost (#122).
   D-041's scale: the uplift lowered along three trunk valleys, so the island drains through
   basins of 23, 18 and 12 km² where the dome's largest were 11, 11 and 9, with a lake's bowl on
   each trunk, the lower courses graded to the sea, and the rivers under 3 km² brooks of
   nature's size (#123, `--island-basins 0 --island-grade 0 --no-brooks` for the island before).
   The large mouths at the sea split round one or two bars of sand standing over the water
   (#127, `--no-bars`), and they keep their sand from afar. The owner judged the rivers and the
   new island natural enough to move on (2026-10-02, #112 and its parts closed).
   **Demo:** `island` — a 16 km island from seed, orbit-to-ground on the planet variant,
   golden shots at four times of day. Its first step ✅ (2026-10-02, #96): `cargo run -p
   island`, the four golden shots in the batch and a tour (`docs/demos/island.md`, "The island
   demo"). The planet variant is decided (D-056, 2026-10-09: Earth's radius, noise first, a
   `planet` demo of its own; #220) and researched
   (`docs/research/planet-terrain.md`, 2026-09-26): tiles as cluster-DAG props per cell of
   D-037's clipmap with skirts and halos, the six level-0 tiles always resident, horizon culling
   by an occlusion point per tile, swaps allowed under a pixel of error and judged by ꟻLIP, the
   island placed as an uplift override of the coarse genesis.

## Phase 3 — Simulation, physics, materials, weather

**The plan, step by step** (the owner's brief of 2026-10-02: simple dedicated environments
first, one per kind of object, then a demo where everything comes together; keep the shared
networked world in mind, but test locally first, since a single-player game has no server to
run the physics). Each step is an issue and a scene of `physics-lab` with its numbers and its
hash (`docs/demos/physics-lab.md`); the island is where they come together.

1. **The binding** ✅ (#136): Jolt 5.6 in `forge-physics`, deterministic across platforms and
   thread counts; `physics-lab --lab drop`, a pyramid under a rain of barrels, rocks and balls.
2. **The fixed tick, record and replay** ✅ (#137, `forge-sim`): the simulation at 60 Hz driven
   by commands stamped with their tick, its state saved, restored and digested; a single player
   runs it in-process (its own local server), a multiplayer game on the server with the clients
   predicting (D-010). `physics-lab --record`, `--replay` and `--net MS`: a server, this
   player's client and a bot's over in-process links that delay and lose packets.
3. **Water** (✅ on the sea, #138: `physics-lab --lab sea`, the boat from Blender through glTF,
   driven with the arrow keys; ✅ on the island's rivers and lakes, #177: its barrels as Jolt
   bodies on the rivers' current, the ground as height fields): buoyancy from the submerged
   part of each hull (Kerner's triangles, D-009) on the water we render: barrels, logs, crates,
   then a boat with a propeller and a rudder; then the
   island's rivers and sea. The same pool tests caustics, light shafts under the water and the
   surface seen from below.
4. **Walking** ✅ (#139, `physics-lab --lab walk`): a character controller (Jolt's
   `CharacterVirtual`): pushing crates, stairs, ramps, a moving platform; a moving deck with the
   island's boats. ✅ on the island (#196, Enter or `--walker`): the same character on Jolt
   height fields of the drawn ground, cut in tiles round it as it goes.
5. **Vehicles and flight:** a car ✅ (#140, `physics-lab --lab drive`: Jolt's
   `VehicleConstraint`, springs, a geared engine, a handbrake; a ramp, a slalom, a wall of
   crates), the boat (step 3), a plane ✅ (#141, `--lab fly`: lift and drag per flying surface,
   `forge_physics::aero`; a runway and a 40 km field), a rocket ✅ (#148, `--lab rocket`: thrust
   vectoring, roll jets, fins as flying surfaces), a spaceship in zero g ✅ (#150, `--lab space`,
   a sci-fi ship from Blender over a planet under the stars since 2026-10-03:
   momentum kept through a crash into floating crates). Left: fuel burning off, the
   wind through `Air`.
6. **Destruction:** a brick wall of bonded bricks with breakable joints ✅ (#142, `--lab break`:
   mortar that breaks on load or strain, a wrecking ball, a column shattered into Voronoi pieces
   cut ahead of time); left: rocks and asteroids fractured on impact (#24, #12), a ship's hull
   breaking open on its decks (#89). The goal beyond, for later (the owner, 2026-10-17): one
   destruction model, as Star Citizen's Maelstrom, for the environment, the entities and the
   armour actors wear, by material, thickness and force (#279).
7. **Creatures:** powered ragdolls ✅ (#143, `--lab creatures`: a mannequin and a dog modelled
   in Blender, Jolt ragdolls whose motors drive moving poses); skinned ✅ (#165, Phase 7's
   start: glTF skins and clips read by `forge-anim`, GPU skinning, the bodies' BLASes refitted,
   so the creatures bend instead of being jointed). The clips through the motors ✅ (#167,
   2026-10-08: idle and walk, inertialized switches, the dogs walking circles; two-bone IK and
   look-at). The slime as a soft body ✅ (#179). The feet on uneven ground and their
   foot-down events ✅ (#167, `--lab course`). A flyer ✅ (#184, `--lab flyer`: gulls from Blender
   on their wings' lift, beating and gliding round a circuit).
8. **Fluids:** the authoritative water model, a dam break ✅ (#144, `--lab flood`:
   `forge_physics::shallow`, a staggered grid of columns, drawn as a pool by the water pass),
   two-way coupling ✅ (#151: what floats pushes the water aside, its volume under it a thickness
   that the water's slopes see), the GPU's finer layer shadowing it ✅ (#162: 6.25 cm cells over
   the lab's basin, pulled towards the columns each frame, +0.30 ms) and spray off its front and
   where it strikes the walls and blocks ✅ (#162, drops from the splashes of #107); left: the
   layer as a window round the player on the island.
9. **Materials:** footprints in sand and snow ✅ (#185, 2026-10-08, `--lab yard`: D-007's
   deformable layer, `forge_physics::deform`, a grid of the soft material's thickness that the
   dogs' footfalls press, packed or heaped in a rim and slumped to the material's slope; drawn by
   the skin pass raising a ground mesh by it, so the prints take shadows); mud and wheel tracks ✅
   (#186: mud that heaps nearly all it moves; a car's wheels pressing their patches swept along
   their travel each tick, unbroken ruts with berms beside them); the car sinking and slowing in
   mud ✅ (#187: its beds as Jolt height fields edited in place, felt by wheels alone; a rolling
   resistance from each wheel's sinkage, each material's grip); low, even berms and tyre treads
   ✅ (#189, #188: the tread in a relief drawn over the layer, a road tyre's grooves since #193,
   the wheels on rays); wheels spinning
   and digging in ✅ (#191: a wheel's slip from its spin tears the ground from under it along its
   round and throws it behind; the car stops in deep sand and pulls away hard); the spray a
   spinning wheel throws ✅ (#192: grains of its bed as #107's splash particles, coloured, lit as
   lumps); the dogs' beds as ground ✅ (#194: their paws planted on them by their IK, their
   footfalls found on them); the layer round the player on the island ✅ (#197: the beach's sand in a
   window 12 m square at 2 cm that follows the walker, drawn as the ground in its place, its
   footprints pressed). The material row in physics ✅ (#203, `--lab materials`, the
   `materials-yard` demo's first step: brick, wood, sand, snow and ice patches whose bodies take
   their friction and restitution from one table, crates holding or sliding on ramps of each,
   balls bouncing, the walker's grip from its sole and the ground's row, sliding 3.6 m to a stop
   on the ice). Its footprints ✅ (#205: the walker's boots printing beds on the sand and the snow
   patches, its stride the island walker's). The island's ground in the material row ✅ (#206:
   a row for each of its layers, the walker's grip from the one under its feet, from 0.41 s to
   reach 3 m/s on granite to 0.76 s in the lakes' mud). Left: the weather refilling the layer
   and sound from the material row.

Later tests for an advanced demo: a domino run that ends the same on two machines (✅ #146, `--lab
dominoes`: 300 on a spiral, replayed to the same digests), a ship in a
storm losing its cargo, a dam bursting down an island valley, a rockfall from the tors, a bridge
collapsing under a convoy (✅ #147, `--lab bridge`: a timber deck of breakable joints, four cars on
an autopilot; it holds the first and falls under the second), a networked tug-of-war on one crate
at 100 ms (✅ #149, `--lab tug --net 100`: a sled two players pull, the client corrected on each
change of the bot's pull and ending where the server is).

The items below are the phase's original outline; the plan above orders them.

1. `forge-sim`: `bevy_ecs` + Forge executor, fixed tick, frame packet to the renderer,
   simulation LOD, determinism digests.
2. `forge-physics`: bind the chosen engine (D-009), one space per construct, terrain and
   cluster collision from the same data, character controller, vehicles, buoyancy.
3. Materials in practice: friction/restitution/sound/tags from the material row; deformable
   layer for snow, sand, mud (footprints, wheel tracks) written by contacts and rendered by
   displacement (first steps ✅ #185, #186: sand, mud and snow beds the dogs' footfalls and a
   car's wheels press, `--lab yard`);
   weather state mutating wetness/frost/snow.
4. Fluids: shallow-water heightfield near the player coupled to rigid bodies; particles
   for splashes; the mid/far tiers from Phase 2.
   **Demo:** `materials-yard` — walk from brick to wood to sand to snow to an ice lake;
   footprints, slipping, sound and wetness change from one table; push crates into water.

## Phase 4 — Lighting tiers

1. T1 hybrid: ray-query DDGI probes, ReSTIR direct lighting, hybrid reflections (the sky's
   term ✅, issue #49, D-031: Fresnel-weighted from the sky-view table; mirror rays in the
   glass ✅, issue #50; coated glass ✅, issue #56), NRD. Ahead of the probes: the sky's irradiance ✅ (#47) and GTAO ✅ (#48, D-030).
   The probes ✅ (issue #53, D-036, the owner's pick of 2026-09-25): five cascades of DDGI
   probes around the camera, updated by ray queries every frame, in place of the open sky's
   light: sky occlusion at street scale and bounce light that follow the sun through `--day`,
   1.05 ms at 1440p. The sky's reflection dims with them ✅ (#68: the probes' light towards
   the mirror direction over the open sky's, 0.11 ms at 1440p). Woken where movers pass ✅ (#69,
   2026-10-02, with #79). A cheaper lookup ✅ (#70: the probes of under 5 % of the weight
   skipped, 0.14 ms at 1440p; a pass of its own had saved only 0.09 ms).
2. Shadows: the sun's by ray query ✅ (issue #45, 2026-09-25, D-029: a BLAS per mesh from a cut
   of its DAG, a TLAS over the city's million instances, 0.14 ms of rays at 1440p; the
   ballad's rocks in #46, 0.03 ms); soft shadows ✅ (issue #54: the sun's disc over TAA's
   jitter, 0.02 ms at 1440p); structures that follow streaming and motion next.
3. Clouds (Nubis-style; a first layer ✅ on by default at 0.45, #145: cumulus from a weather map and
   Perlin–Worley noise, lit by octaves of multiple scattering, 0.21 ms), froxel fog (the first froxel volume ✅: the ballad's dust, #58, D-032), night sky (first step ✅, #164, D-046); weather rendering (rain, snow, lightning,
   wet surfaces) driven by the shared weather state (D-034) and its director. The sun already moves: `city-blocks --day`
   (issue #57) runs sunrise to sunset with automatic exposure.
4. T2/T3: ReSTIR GI, radiance cache, Ray Reconstruction, path-traced reference with cluster
   acceleration structures.
   **Demo:** `dusk-town` — seeded coastal town, dusk to night, 20 k emitters, a storm front,
   rendered on every tier with the path-traced tier as the reference image.

## Phase 5 — Netcode

1. `forge-net`: transport (D-010), versioned protocol, connection tokens, link conditioner ✅
   (#268, 2026-10-16: QUIC on loopback through a seeded conditioner, headless, `docs/demos/net.md`).
2. Replication: snapshots, delta compression, quantisation, priority accumulator,
   cell-based interest management, authority handoff between workers. Snapshots, deltas,
   quantisation, the accumulator and interest by cells ✅ (#268, 2026-10-16: 100 clients over QUIC at
   23.6 kB/s each for 10 minutes with 100 ms and 2 % loss, on loopback); the handoff in one process ✅
   (#268, 2026-10-23, `forge_sim::authority`: 200 bots across a two-worker boundary stepping to the
   bit as one worker, stale writes fenced by epochs, a worker away covered), and over QUIC
   (`forge_net::layer`: a worker killed covered without losing a tick).
3. Prediction and reconciliation (input queues that wait rather than repeat), lag
   compensation, replays. Pacing ✅ (2026-10-23, `PaceClock`: the server's measure of the lead,
   the client's rate from its error, no command late once settled); lag compensation's history,
   the client's interpolation and the moment a shot carries ✅ (eight clients from 20 to 250 ms
   round trips meeting what they saw, in one process); corrections faded on screen and replays
   ✅ (2026-10-23: the server records what it applies with its state every 10 s, a replay starts
   at any tick and reaches every digest); a shot in a scene ✅ (2026-10-24, the physics lab
   over 100 ms and 2 % loss: 46 shots at moving dogs, each meeting on the server the body its
   shooter's prediction showed; the interpolated kind of scene, with the rewind, still to come).
   **Demo:** `hundred-bots` — 100 headless bots over a 100 ms / 2 % loss link on the server
   PC, two workers with a boundary across the island, bandwidth per client measured. On loopback
   ✅ (2026-10-23, `net-loopback --clients 100 --replicate 3000 --workers 2`: the clients' crowd
   stepped by two workers through the layer, 22.5 kB/s a client); the server PC waits for the
   owner's word.

## Phase 6 — Audio

1. `forge-audio`: real-time thread, mixer graph, streaming decode, voice management ✅
   (#267, 2026-10-16: built and tested headless, `docs/demos/audio.md`; the device in
   `audio-demo`, which the owner starts). In the app since 2026-10-21 (#318): forge-app owns the
   device in interactive runs, never in scripted ones; a cap per family of voices; the village
   plays its ambience, the player's steps and the pursuers' boots through walls. The owner's
   check by ear is pending.
2. Spatialisation and occlusion (D-011), material-driven footsteps and impacts, weather and
   medium ambience, underwater. Started (#267, 2026-10-16): panning, distance, air absorption,
   occlusion through Steam Audio's material presets, Doppler and reverb zones, headless;
   then footsteps and impacts synthesised for six surfaces, and ambience beds (wind, rain,
   cicadas, birds, the sea, under water) the hour, the weather and the medium drive, the world
   muffled under water by a filter on its bus; Steam Audio's HRTF (feature `steam-audio`) and
   recorded birds. Material-driven ✅ (2026-10-23 and 24): the material record's sound layer, the
   village's and the island's footsteps by the ground under them, the physics lab's impacts by
   their two bodies' rows, all made on the audio engine's maker thread.
   **Demo:** `forest-to-cave` — walk from a forest into a cave in the rain; occlusion,
   reverb and material sounds change without any scripting.

## Phase 7 — Animation

1. `forge-anim`: clips ✅ and GPU skinning ✅ (#165: glTF skins and clips, poses sampled and
   blended, the skin pass and refitted BLASes); playback with inertialized switches and a blend
   space ✅ (#167, 2026-10-08), packed clips ✅ (#167, a quarter to a third of their bytes);
   two-bone IK and a look-at ✅ (#167; the lab's mannequins watch the dogs); the feet on uneven
   ground and foot-down events ✅ (#167, `--lab course`).
2. Motion matching for the player; powered ragdolls tracking poses; hit reactions (the strength
   schedule ✅, 2026-10-24: a blow weakens the struck parts' motors, recovered over 0.6 s, saved
   and replayed with the world; a dog felled by a hard blow or a tilt past 50° lies, then rises);
   contact events to the material layer (the contacts begun in a step, with where and how fast ✅,
   2026-10-23, `World::contacts`; their sounds by material ✅ the same day: the material record's
   sound layer, both bodies ringing with the softer setting the contact, `physics-lab`'s impacts;
   their marks, D-079 ✅ 2026-10-24: a pool of run-time decals, scuffs and prints first, bullet holes
   later with parallax depth).
3. Generated creatures: gait synthesis for procedurally generated bodies.
   **Demo:** `rough-ground` — a biped and a generated hexapod cross rough terrain, get
   shoved by a physics object and recover; footprints in snow.

## Phase 8 — Vegetation and authored materials

1. Tree growth (space colonisation, self-organising), bark and leaf materials, wind.
2. Rendering ladder (D-013) with measured distance bands; GPU placement rules.
3. Trim sheets and regional material sets for buildings; shape grammars picking trim
   regions; decals and layering.
   **Demo:** `four-km-forest` — a 4 km forest at 120 fps with the full ladder and a village
   built from one regional trim set.

## Phase 9 — Memory and streaming

1. Allocators (frame arenas, pools, GPU sub-allocation policy), budgets and telemetry.
2. SSD streaming: async I/O, GPU decompression, page-granular residency for clusters and
   virtual textures; Resizable BAR upload paths.
   **Demo:** fly-through at 300 m/s with residency and bandwidth graphs.
3. **Worlds far larger than the island, up to planets and a galaxy** (the owner, 2026-10-09).
   Two stages, as D-053 splits them:
   - **Generation** keeps whole products where it must: a world, a planet, a place or an
     entity made complete, through the derived-data cache (#208). It produces the packages
     and assets a game ships. For the demos the cache alone is enough.
   - **A game** loads those results optimised: in packages (#214), chunked along
     `forge-world`'s cells (the flat grid, the cube sphere, the sectors), compressed (#215),
     and streamed by distance. A game's town drives it (#338, 2026-10-21): a scene's pages
     streamed (step 1), its dynamic scene holding movers and skinned meshes (step 2, 230b6add),
     a cell's content added and removed as one record (step 3, built 2026-10-22: the editor's
     in-place edits, the probes' region sets (23505d6e), the glass's pane sets, the lamps by
     stable ids, the pool of movers static instances are promoted to while they move, and
     `CellSystems` adding a cell's rooms, panes and lamps beside its edit), the streaming plan
     driving it (step 4: `CellStreamer` and a game's `CellSource`, built 2026-10-22; the far
     cells' proxies: D-077 accepted the same day, B, a proxy per cell swapped in one edit, built
     the same day);
     the loads profiled (#345, 2026-10-22: the long starts are the shaders, the upload a small
     share).
   - **Generation at run time** stays possible where a game needs it: the same makers, run
     by the engine for a chunk on the fly instead of loading it.
   - **Still to find:** how to generate whole worlds, planets included, so that their chunks
     can be made or loaded alone. Erosion and rivers are global today. Each needs its own
     research and decision when its phase comes.
   - **A galaxy's sky** (#223, researched 2026-10-10 in
     [research/galaxy-sky.md](research/galaxy-sky.md)): every star seen is a system to point at
     and jump to.
     - A magnitude-limited query over a tree of cells sorted by brightness gives the sky in
       milliseconds a jump.
     - A bridge telescope and the galaxy map are the same query, run with another field and
       limit.
     - A coarse volume holds the light too faint to draw.
     - Its decision comes with the galaxy, after D-057.

## Now — Mission maps drive the core (D-062)

**Since D-083 (the owner's go, 2026-10-29), in this order:**
1. An authored scene, Amazon Lumberyard's Bistro, by day and at night.
2. A path-traced reference of it.
3. The night lighting measured against that reference, then redesigned.
4. The private city-game reference test of Phase 10, one district.
5. In parallel, the village's layout rebuilt so that bad shapes cannot occur.

One theme at a time; done when the owner accepts it.

The owner's decision of 2026-10-15: small, fully generated places with a mission each drive
the core technologies, which the city and the demos take back. The engine stays public; the
game (scenarios, missions, licensed assets) is a private repository, as the city sandbox.
1. **The first map:** a Mediterranean village from the city's buildings, in a local forest,
   entered on foot: enterable buildings from a structure generator, props, plants, the day
   cycle, one objective (a test mission written for the village, `city-plan --mission`, #287,
   2026-10-23). No enemies or weapons until it looks right still and moving.
2. **The check per commit:** the gate, then one seed, six views and a walked path against an
   accepted set, two minutes. The tiers run at milestones on the owner's word.
3. **The core, in order:** geometry and LOD correctness; materials (trim sheets, decals,
   layering: decals in the resolve from a world grid, D-074, #304, built 2026-10-19: the walls'
   grime, the paving's wear and cracks, row decals in the layered class; the
   ground's blend map after them); the forests' ladder and grass (D-075, #302, #300, decided
   2026-10-19: the BLAS split done (#307), the mid level's crown shells cooked (`grown_shells`),
   the ladder record and dithered crossing built behind `--tree-ladder` (#302, the far woods whole
   and the frame 0.35 ms shorter from the air), the far shadow rays meeting opaque proxies with it
   (step 3, `shadow/trace` halved from the air); followed down a game's tree → stand-in → far
   step, three crossings, #332, 2026-10-22; the GPU grass pass built the same day behind
   `--grass`, #300: blades in the visibility buffer from a map of the ground, swayed by a wind,
   out to 50 m, stopping at the lawn's edge within a ninth of a cell;
   the impostors the same day behind `--impostors` (baked for each species and age before the
   first frame, drawn after the resolve where the shells fade, lit as the leaves with a ray into
   the far shadows' world), their atlases cached and block-compressed, 1.0 MB a kind; the ladder
   and the impostors on by default in the village since 2026-10-25 (the owner, after the flight
   in: the clouds' shadow on the impostors, the crowns kept whole, the shells' tone fitted); the cards' opacity
   micromaps, the last step, on in the village 2026-10-23, #333: the sun's rays 10–21 % cheaper, the same picture); structures with interiors, lit by their
   lamps at night (D-065, #270: the houses' lamps as data, the rooms as light lists and the probes lit by them, built 2026-10-18; RTXDI
   compared, and the street lamps by it behind `--street-restir`); flora; the particle system (smoke, dust, fire, rain,
   sparks; D-064's step 1 built 2026-10-18, #271: emitters as data, the lab's smoke yard);
   characters' animation (imported rigs' root frames, root motion, masked and additive layers
   built 2026-10-19, #310, #311, #313; the data-driven state machine, #312, the same day; its layers on a joint's subtree, an aim over a walk, #329, 2026-10-21); navigation (D-076, #317: `forge-nav`'s walk field, links and A*, the village's rooms reached from the street, 2026-10-19; the same day passages as data and crossings, #316: a walker vaults the low walls it walks into and climbs through open windows; following and ORCA avoidance with turns at narrow doors; walker pieces and glass panes changed at run time, #324, #325; field tiles round the agents and the pursuers' scene (`city-plan --pursuers`); static instance edits (#323), the sun's ray start by the mesh's cut (#326) and doorways switched with their doors (#327) built 2026-10-21); sound (in the app since 2026-10-21, #318), fauna (the village's animals, 2026-10-23, on by default since 2026-10-24) and networking,
   the last three in parallel sessions off
   the GPU: #267 sound, #268 networking, #269 flora and fauna.
4. **Then the first scenario:** zombies (melee); later a base to infiltrate, a solo fight.
5. **Rendering:** RT-first; DLSS 4's features, a neural radiance cache, path tracing when the
   quality asks; no non-RT fallbacks for new work. On 2026-10-21, from a game's playtest: specular
   anti-aliasing (Toksvig on normal maps, geometric on curved meshes, #331), probes that settle in
   about half a second after a door opens (#336), local exposure on in the village (#275), the
   far rooms' light blended at the probe grid's edge (#334), and glass that is no longer
   perfect: each pane its tilt, waves, glazing, haze, grime, blind and the sun's glint (#339,
   `research/glass-credibility.md`). On 2026-10-22–23, from the same playtest: a far wall that brightened
   as the finest probe cascade reached it (#353), its change spread over 4 m and the coarser
   cascades' bounce no longer darkened in rooms. Room probe grids fixed it (D-078, built the same
   day, `research/probe-levels-indoors.md`): a room's light no longer depends on which cascade
   reaches it (0.5 levels against 23), for +0.02 to +0.26 ms on the serial frame. The ambience follows the place: cicadas in the
   trees, fewer doves, the outside muffled indoors (#350).

## The integration target — The city sandbox (D-059)

The owner's direction of 2026-10-10: a private city sandbox, built as if for a game release,
drove the engine's work to 2026-10-15; it is now the integration target of the maps' core
(D-062), with its own faults fixed in short sessions. The engine stays public; the sandbox does
not (D-059, 1).
- **The city:** a current European city a few years ahead, much greener, by the sea with a
  river.
- **The people:** a million persistent people.
- **Transport:** public transport only.
- **The player:** first person; multiplayer from the start.

The research is `assets-and-licences.md`, `population-simulation.md`, `procedural-content.md`,
`city-generation.md` §7–§19, `people.md` and `transit-and-vehicles.md`. The steps:
1. **The city's plan judged as a map** (`forge-procgen::city`, `docs/demos/city-plan.md`).
   Built 2026-10-11: districts, tensor-field streets, blocks with courtyards, parks by the
   3-30-300 rule, lots, tram lines covering the blocks, boat crossings, a checks map.
2. **Buildings** from the grammar and module kits (D-039), first style set a Mediterranean-European
   perimeter block; far proxies; materials with a history. Begun 2026-10-11:
   - masses per lot under a style bible (#246);
   - facade textures (window bays, shopfronts), drawn in 3D by `demos/city-plan`;
   - buildings from a split grammar and the first kit near the view (#247): shutters,
     balconies, shopfronts, entrances, cornices;
   - tiled roof rows under one ridge, no sliver masses;
   - squares and five landmark models.

   Next: the module grid, a proxy per building (#247).
3. **Vegetation:** trees, grass, parks. Begun 2026-10-11: street, park, quay and courtyard
   trees as instances.
4. **The player** in the streets in first person; interiors by use in speed tiers. Begun
   2026-10-11: walking in first person among the masses (`city-plan`, Enter).
5. **Night:** many local lights. Previewed 2026-10-11: lit windows. The probes flood the scene
   with them (#254).
6. **People:** the human runtime and crowds at scale. Begun 2026-10-11: the population on foot
   round the camera, placeholder figures on street routes (`city-plan --people`).
7. **Public transport:** trams, public automated taxis, boats. Begun 2026-10-11: trams on
   their timetables, moving along double tracks, people boarding them; river shuttles (#253).
8. **The population server:** event-driven records in `forge-sim`, 1 M then 4 M. Begun
   2026-10-11: 4 M people on six workers with one digest, snapshots of the running state
   (#250).
9. **Ambient audio.**

## Later — Smart systems: prediction, importance and budgets (#222)

The owner's idea of 2026-10-10: load what the game will most likely need next, draw and update
precisely only what matters for the view and the game, keep every scene fluid, on the client and on
a networked game's server, with heuristics first and trained models where they fit. The research is
[research/smart-systems.md](research/smart-systems.md). In order:
1. **For the planet's streaming, no new decision needed:** a lead along the velocity in free
   flight, a speed cap on the finest level, speculative page requests in a queue of their own,
   edits sliced by error, stale cooks dropped, and a spike recorder that names the worst frames.
2. **With Phase 3's `forge-sim`:** a significance service, one score per entity and millisecond
   budgets per category; population spawned out of sight; a frame-time governor, off by default.
   A decision proposal (D-057) first, with the research's table of what may be learned under D-016.
3. **Learned models:** test bots before predictors; vendor upscalers stay optional; neural texture
   compression tried as a cache codec; nothing learned on the simulation's tick.
4. **The server (Phase 5):** interest by cells and accumulated priority plus each client's view,
   server-side significance, models off the tick on recorded replays.

## Later, low priority — Graphics settings and a dev console (#160)

The owner's request of 2026-10-03: a graphics menu as games have, its preset fitted to the
machine at first start and every setting still changeable. The subtler, technical settings go in
a dev console, as named variables changed at run time. While in development Forge keeps the best
techniques on, and new options stay flags and keys. The tone curves of D-045 are the first such
setting.

**Built:** the console and its settings (D-069), the presets and the first launch's choices
(D-081), and the settings screen of graphics, display, sound and controls, applied live (D-092,
#377), with DLSS's and FSR's modes in the galleries. Open: presets fitted by a measured frame
time.

## Phase 10 — The games again

Rebuild `tropical-island` (#81), `world` and `shooter` (#82) on Forge, in that order,
reusing their generation rules and lessons.

**With Phase 10, a private reference test (the owner, 2026-10-25):** a shipped open-world city
game's own maps and assets, from the owner's copy, loaded into Forge in a private side session (as
the private town of D-062's reference work): the target is at least its performance and its
image. Nothing of it enters this repository or is published; the side session sends what the
engine needs to the main session, in generic wording.

**Pulled forward (the owner, 2026-11-01; D-083 amended, D-094):** it starts once the pbrt-v4
pass of the calibration is done, before any other scene test, and is worked as a game in
production: one district's own data through Forge's pipeline, held to D-094's frame (120 fps at
2560 × 1440 through DLSS or FSR, 60 preferred and never under 30 in a cinematic's detailed shot,
fluid at speed and while streaming), and compared with the shipped game on the same machine, the
owner capturing the game's pictures and frame rate from a shot list.
