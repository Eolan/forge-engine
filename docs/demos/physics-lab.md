# Demo: physics-lab

Phase 3's first demo (`docs/ROADMAP.md`, "Phase 3"): small scenes of bodies on a flat floor,
each one a test of the physics with its numbers and its determinism hash. The owner's plan
(2026-10-02): simple dedicated environments first, one per kind of object or effect (rocks,
barrels, boats, planes, rockets, fluids, creatures, destruction), then a demo where everything
comes together, which is the island.

```
cargo run --release -p physics-lab
cargo run --release -p physics-lab -- --lab drop --fixed-step
```

`physics-lab` holds the lab's scenes and flags (`demos/physics-lab/src/lab/`, since #216). It runs
them in `city-blocks`' shared app through its scene interface (`city_blocks::scenario`): the app
draws a scene and runs its frames, and the scene says how it is lit, where its camera starts, and
drives its world. So the lab shares the city's renderer, keys and options (the sun, the probes,
TAA, `--view`, `--capture`). **Space** throws a ball from the camera at 25 m/s; **Enter** takes
the scene back to its start.

| Scene | What it tests | State |
|---|---|---|
| `drop` | the binding: boxes, cylinders, spheres and convex hulls falling, stacking, rolling and going to sleep; the determinism hash | ✅ #136 |
| `drop --record`, `--replay`, `--net MS` | inputs as commands, recordings replayed to the same digests, a server and predicting clients over a lossy link | ✅ #137 |
| `sea` | buoyancy on the sea we render: crates, barrels, logs, balls and a Blender boat afloat, rocks that sink, a jetty | ✅ #138 |
| `walk` | a walking character: stairs, ramps, a moving platform, crates to push, blocks to jump onto | ✅ #139 |
| `drive` | a car on wheels and springs: a jump ramp, a slalom of barrels, a wall of crates | ✅ #140 |
| `fly` | an aeroplane on flying surfaces: a take-off from a runway, turns over a wide field | ✅ #141 |
| `rocket` | a rocket off a launch pad: thrust vectoring, roll jets, fins as flying surfaces | ✅ #148 |
| `space` | a sci-fi spaceship in zero g over a planet under the stars: momentum kept through a crash into floating crates | ✅ #150 |
| `break` | destruction: a brick wall held by mortar that breaks, a wrecking ball, a concrete column that shatters | ✅ #142 |
| `creatures` | powered ragdolls: mannequins on stands and dogs modelled in Blender, their motors driving moving poses | ✅ #143 |
| `course` | the dogs on uneven ground: three steps of 5 cm and a 10° ramp, walked up and back, paws planted by IK | ✅ #167 |
| `flyer` | gulls from Blender flying a circuit on their wings' lift: each wing's arm and hand and the tail as flying surfaces posed by the clip, beating to climb, gliding above | ✅ #184 |
| `yard` | the dogs over beds of damp sand, mud and fresh snow pressing their prints in, a car ploughing treaded ruts through its own, sinking and slowing in the mud, spinning its wheels, digging in and throwing a spray of sand where it pulls away in the sand: a deformable layer each, drawn by displacement through the skin pass, the car's as ground | ✅ #185 to #189, #191, #192 |
| `materials` | the material row in physics: patches of brick, wood, sand, snow and ice, every body's friction and restitution from one table; a wooden crate on a 20° ramp and a falling ball on each; the walker crossing them and sliding to a stop on the ice | ✅ #203 |
| `flood` | a dam break: the authoritative shallow-water model, drawn through the GPU's finer layer that shadows it, carrying what floats, which pushes it aside | ✅ #144, #151, #162 |
| `tank`, `tank-bench`, `tank-hole`, `tank-blocks` | a dam break in a glass tank: the GPU's particle liquid (D-044), drawn through the glass; the same tank as a bench to tune by; a jet through a round hole in the gate; the water round concrete blocks | ✅ #156 |
| `room` | a plain room to measure sharpness by: white walls, black squares turned 5°, a floor of squares, the sun alone; `--pan` and `--dlaa` to compare (the owner's report of a blurry image) | ✅ #159 |
| `dominoes` | an advanced test: a 300-domino run on a spiral that ends the same, replayed | ✅ #146 |
| `bridge` | an advanced test: a timber bridge that stands empty and collapses under a convoy of cars, replayed | ✅ #147 |
| `openings` | three rooms in a row, the first lit through an open window, the next two only through doorways, with the village's regions and room grids: what an opening lets into a house's probes, against the path | ✅ #446 |
| `tug --net 100` | an advanced test: a tug-of-war on one sled, this player against the bot over a lossy link | ✅ #149 |
| skinned creatures, the GPU's shallow water, splashes | the later steps of the plan | planned |

## The binding (`forge-physics`, issue #136)

Jolt Physics 5.6.0 (D-009) is vendored in `third_party/jolt` and built from source by the
crate's `build.rs` through `cc`, on Windows (MSVC) and Linux (gcc) alike, with the flags Jolt's
CMake sets for `CROSS_PLATFORM_DETERMINISTIC` and `DOUBLE_PRECISION`: precise floating point, no
fused multiply-add, AVX2 without FMA on x86-64. The build takes about 25 s on the 9800X3D and is
cached after that.

Between Rust and Jolt sits a C layer of Forge's own (`crates/forge-physics/cpp/forge_jolt.h`),
written after JoltC (Second Half Games): opaque shape handles, the layer set-up, and calls that
read or write many bodies at once (one call returns every body's transform). It is bound by
hand: no bindgen, no libclang; a test checks the C structs' sizes against their Rust twins. The
safe API has shapes (box, sphere, capsule, cylinder, convex hull, static mesh, offset), bodies
(static, kinematic, dynamic; friction, restitution, damping, mass, swept collision, asleep at
the start), the step, transforms, velocities, sleep, impulses, forces, a ray cast, and the
whole state saved and restored.

## Determinism

The tests drop a pile of 256 bodies (boxes, balls, cylinders, rock hulls), their rotations made
without trigonometry, and hash every body's transform to the bit after 5 s:

| Check | Result |
|---|---|
| the same run twice | the same hash |
| 1, 2, 4 and 8 threads | the same hash |
| saved at tick 100, run on to 300, restored to 100 and run to 300 again | the same hash |
| MSVC on Windows, g++ 15 on Linux (WSL's Ubuntu) | the same hash, `0x3e65693b88928ad9` |

The last is a test against a constant, so CI's Windows and Linux runners check it on every
push. These are the first, second, sixth and the cross-platform tests of
`docs/research/physics-fluids.md` §6; the rest (bodies added far away, a different insertion
order, record and replay across runs) come with the fixed tick in step 2.

## `drop`

A stepped pyramid of 204 sandstone blocks (0.8 m, 2300 kg/m³, eight layers), and 260 bodies
dropped onto it and around it from 8 to 45 m, turned and spinning at random: 100 red barrels
(60 kg cylinders), 100 rocks in three sizes (convex hulls of the city's boulder meshes, 0.35 to
0.65 m), 60 orange balls (0.25 m, bouncing). 32 more balls wait asleep under the floor for
Space. 496 bodies in all on a 800 m floor; the movers of #79 draw them, with their shadows,
motion vectors and the probes they wake.

![The rain in mid-air at tick 90, and the pile at rest at tick 600](images/physics-lab-drop.png)

The physics ticks at 60 Hz whatever the frame rate; the movers are drawn between the last two
ticks. With `--fixed-step` a frame is a tick, so a capture at frame N shows tick N; the log
gives the hash at ticks 60, 300 and 600 and over the run. Jolt has no rolling resistance: the
barrels' and the balls' spin is damped (0.3 a second) to stand in for it, and a ball still rolls
far before it sleeps.

Measured on the 9800X3D and the 5070 Ti at 1600 × 900, `--fixed-step`, 600 ticks:

| | |
|---|---|
| the world ready (shapes, 496 bodies, the broad phase, the state saved) | 204 ms; the state 82 KiB |
| a tick, 5 workers and the caller | mean 0.56 ms, p99 0.80 ms, max 0.89 ms |
| awake at tick 60, 300, 600 | 260, 452, 340 of 496 |
| the frame (GPU and CPU) | p50 1.15 ms, p99 1.77 ms |

## Commands, recordings and the network (`forge-sim`, issue #137)

The lab's world is a `forge_sim::Simulation`: it ticks at 60 Hz, saves, restores and digests
itself (its bodies' transforms and velocities to the bit, the tick, the next ball to throw).
What a player does reaches it as commands stamped with the tick they act on, applied in a fixed
order (by player, then by number) whatever order they arrived in: Space is a `Throw` (a ball
from the camera), Enter a `Reset` (everything back to the start; the clock runs on).
`--throw-every N` throws as Space does every N frames.

**Recordings.** `--record FILE` writes the session's commands and a digest every second at
exit; `--replay FILE` plays them again in place of the keys and checks each digest. A session
of 601 ticks and 13 throws replays to all 10 digests, and to the same digests at ticks 60, 300
and 600 and at the end. A recording with one throw left out leaves it at the next digest
(the tests). With `--net`, `--record FILE` writes the server's session instead: both players'
commands as it applied them and its whole state every 10 s; `--replay FILE --seek TICK` starts
the replay at that tick from the state before it (2026-10-23, `docs/demos/net.md`, "Replays").
A replay only shows the session: the keys play no part in it. `--net-quic` takes the players to
the server over QUIC on loopback instead (`forge_net::NetThread`, the conditioner both ways, the
wall clock): the tug-of-war runs as through the links; a scene whose state is over 8 KiB
(`drop`'s 280 KB) is refused, its whole states too big for a lossy QUIC link (`docs/demos/net.md`).

**The network, in one process.** `--net MS` runs the scene through a server and this player's
client, the second player a bot throwing at the pyramid every 2.5 s, over links of MS one way
with 10 % of it as jitter and 2 % of the packets lost, both ways, from seeds:
- the server owns the world and takes every player's commands at their tick; one that comes
  after its tick is taken at the next;
- a client starts ahead of the server by the delay and two ticks, so its commands arrive in time,
  applies its own at once, and sends every command it has not seen acknowledged in each packet,
  so a lost packet loses none; its clock is paced (D-010, 2026-10-23): the server measures how far
  ahead its packets arrive and the client runs a little faster or slower to keep three ticks, give
  or take one: a packet's tick follows its client's step, so a lead of 1 is just in time and 3
  keeps a tick spare (the window's title shows the lead and the pace, `docs/demos/net.md`);
- each snapshot (every 6 ticks) carries the server's state, its digest and the commands taken;
  the client compares the digest with the one it predicted for that tick. When they agree it
  does nothing; when they differ (the other player threw, a command came late) it goes back to
  the server's state and runs the ticks since again with its commands not yet taken (D-010's
  reconciliation);
- a correction is drawn faded (D-010, 2026-10-23): each body and part stays on screen where the
  prediction had it, and the difference fades to 5 % in 0.1 s, by a fixed time whatever its
  size or the body's motion; one more than 2 m off (a ball thrown from its parking place) is
  drawn where it is. Over 600 ticks at 100 ms the corrections moved a body by at most 0.47 m in
  `drop --throw-every 45` (the bot's throws into the pyramid) and 0.31 m in `tug` (the sled when
  the bot changes its pull); the session's last line (`farthest_fade_m`) prints it. The skinned
  parts (the creatures, the slime's points) are still drawn as corrected;
- the corrections that moved nothing drawn are counted (`still_corrections`, the research's
  "corrections of 0.000 m"): none of `drop`'s 3, 4 of `tug`'s 6. There the bot's new pull reached
  the client while the sled held on its friction, so only the bot's control differed. A digest
  covers the whole state, controls included, and the ticks run again are what the next ticks'
  prediction needs; in a reconciliation by position error the same count would be a threshold
  bug.

A single-player game runs the same server in its own process: nothing changes when a second
player joins. With `--net 100 --throw-every 45`, 600 ticks:

| | |
|---|---|
| snapshots taken by this player's client | 99: 96 predicted to the bit, 3 corrected (the bot's throws), 42 ticks run again |
| a correction (the state restored, 14 ticks run again) | at most 9.9 ms |
| a tick: the server, the two clients | mean 2.0 ms, p99 10.9 ms (the corrections) |
| commands taken by the server | all 17, none late |
| bytes down to a client | 280 KB a snapshot (the bodies and the contacts between them), 2.8 MB/s: a whole state, uncompressed |

The last line is what Phase 5's netcode is for: snapshots against an acknowledged baseline,
quantised, only of what a client sees (D-010's budget is 24 KB/s). The tests check the scheme
on a toy world (a lone client is never corrected over 205 snapshots; two clients correct each
other and end where the server is; late commands) and on this one (a session over the lossy
link ends where the server is, to the bit).

## `sea`: what floats (issue #138)

```
cargo run --release -p physics-lab -- --lab sea
```

The open sea the island is drawn with (the same three FFT cascades from the same seed, D-038),
a floor 12 m down, a jetty of planks on twelve concrete pillars, and dropped from 1 to 6 m over
the water beyond its end: 30 wooden crates (600 kg/m³), 30 barrels (60 kg), 16 logs
(700 kg/m³, 3 m), 20 balls, 18 rocks that sink to the floor, and a boat. **The arrow keys**
drive the boat: up and down its throttle, left and right its rudder; **C** puts the camera
behind it. Space throws balls into the water as in `drop`.

![What floats at tick 600, and the boat come about under its motor](images/physics-lab-sea.png)

**The waves on the CPU.** What floats must sit on the waves the GPU draws. `forge_procgen::Ocean`
already synthesises the cascades' spectrum on the CPU (the GPU's agree with it within 3 × 10⁻⁶,
the water check at frame 120); `Ocean::displacement` now gives the height and the horizontal
displacement at a tick for less than its full surface: the phases only where the spectrum has
energy (3 208 samples of 65 536), two real fields in each complex transform, the rows outside
the cascade's band left out, and the rows and the columns spread over the job system with the
same bytes on any number of workers. A cascade takes 0.53 ms; the physics takes the two whose
waves move a hull (the swell and the waves down to 4 m), not the ripples. `SeaHeights` samples
them as the GPU's linear filter reads its images (texel centres half a texel off the transform's
samples) and finds the point under (x, z) by going back by the displacement there, twice: a
point of the surface is found again within 2 cm.

**Buoyancy** (`forge_physics::buoyancy`, after Jacques Kerner's model for boats, 2015). Each
floating body has a closed hull in its frame: a box cut into squares, a cylinder, a ball, or a
model's own shell. Every tick each triangle is cut where the surface crosses it, and each
submerged piece is pushed by the water's pressure at its depth along its normal; the pieces
moving into the water are dragged by it (pressure drag), all of them along it (skin friction),
and near the surface their motion makes waves that carry energy away (radiation damping, which
settles a raft in seconds where the drag alone left it bobbing). The pushes are worked out for
all the floaters in parallel and given to Jolt in one call; a body asleep wholly under the water
(a rock on the floor) is left asleep. The tests: a box under water is pushed by the weight of
the water it displaces, a raft half in by half of it and tilted it rights itself (a cube half in
does not: its metacentre lies under its centre of mass, and the code says so), a moving box is
slowed as a plate would be, a raft dropped into still water settles at its draft to 5 mm and
rests, and a stone sinks.

**The boat** was modelled in Blender 5.2 from code (`assets/blender/boat.py`, run headless) and
exported as glTF (`assets/models/boat.glb`, 280 KB): a 5 m open motorboat with a round-bilged
hull, a raised bow and a flat transom, a blue rim, three thwarts and an outboard motor, 10 248
triangles in four materials, and a second mesh, a coarse closed shell of 427 triangles, for its
buoyancy and its collision. `forge_geom::model::load_glb` (through the `gltf` crate) reads both
with their nodes' transforms; the drawn one becomes a prop (`PropKind::Imported`, cached by the
file's bytes) with a material row per glTF material. In the lab it weighs 420 kg with its weight
30 cm under its hull's centre; its motor pushes 2.6 kN at the propeller along the boat, turned by
the rudder, only while the propeller is under the surface: about 3.5 m/s ahead, and it comes
about with the rudder over. The throttle and the rudder are a command (`Steer`) through
`forge-sim`, so a session with the boat records, replays and goes through `--net` like the
throws; `--steer T,R` holds them from the first frame (the captures).

![The boat in Blender's renderer: drawn (left) and its buoyancy shell (right)](images/physics-lab-boat-blender.png)

Measured at 1600 × 900, `--fixed-step`, 600 ticks, 147 bodies (115 awake: all but the balls not
yet thrown): **1.8 ms a tick** (p99 2.3), of it about 1.1 ms the two cascades of waves and most of
the rest the pushes. A test replays 4 s of the scene (a throw, the boat ahead and turning) to the
same digests: the waves, the buoyancy and the motor are as deterministic as the rest.

## `walk`: a character in a playground (issue #139)

```
cargo run --release -p physics-lab -- --lab walk
```

A character walks the lab's floor: Jolt's `CharacterVirtual` through `forge-physics`, a capsule
1.8 m tall standing on its feet, swept through the world by its velocity. It slides along what it
meets, walks up steps of up to 40 cm, keeps to the ground going down, stops at slopes steeper
than 45°, stands on what moves and moves with it, and pushes what it walks into with up to
400 N. Its state is saved and restored with the world's (the C layer saves the characters after
the bodies, each world numbering its own: Jolt's numbers run across the process, and a server
and a client in one process must agree).

The playground: six stairs of 20 cm, ramps of 20°, 35° and 50° (their angles from
`forge_core::dmath`, so the ground is the same bits on every platform), a red platform
shuttling along x at 2 m/s, six light crates (100 kg/m³: it shoves them) and three heavy ones
(900 kg/m³: they stay), and a pyramid of four layers of blocks to jump onto. **WASD** walk
along the view, **Shift** runs (6.5 m/s against 3), **Space** jumps (5 m/s up, about 1.3 m),
**the right mouse button** turns the view round the player, **X** throws a ball; the camera
stays 5 m behind its head. The walk and the jumps are commands (`Walk`, held until it changes,
and `Jump`), so a session records, replays and goes through `--net`; `--walk X,Z` holds a walk
from the first frame (the captures).

![Halfway up the stairs at tick 150, and through the light crates at tick 240](images/physics-lab-walk.png)

The tests: up the stairs to the top step (0.996 m) and not up the 50° ramp; carried 1 m by a
platform moving at 1 m/s for a second, and the same second again from a saved world to the bit;
and the playground replays a walk up the stairs, a jump and a turn to the same digests. A tick
of the playground (72 bodies, the character, the platform): **0.08 ms** on average, p99 0.22 ms.

### A mission on the playground (issue #287, D-072, D-073)

```
cargo run --release -p physics-lab -- --lab walk --mission demos/physics-lab/data/missions/fetch.ron
```

`--mission` runs a mission record (RON) on the playground through `forge-mission`.
- **What it shows:** the window's title shows the objectives under way, or "mission won" or
  "mission lost". Each change is logged.
- **The items** are drawn as barrels where the mission spawns them, gone once picked up.
- **Determinism:** the mission's state is the world's, saved, restored and digested with it, so
  a session with a mission records and replays to the same digests.
- **`--mission-autopilot`** walks the player to each target in turn; its walks are commands like
  the keys'.
- **Hot reload:** the record's file is read again when it changes, the mission keeping what is
  done (its stage).

The test mission, `fetch.ron`, has three objectives:
1. Climb the stairs.
2. Find the barrel that appears on the floor past the crates.
3. Be back at the start within 30 s, or fail.

In the record's second version (D-073), each objective is a step, and the last is one wait:

```ron
steps: (id: "main", seq: [
    (id: "climb", objective: "climb", until: Inside("top")),
    (id: "spawn", do: [Spawn("barrel")]),
    (id: "find", objective: "find", until: Holds("barrel")),
    (id: "back", objective: "return", until: Inside("start"), fail_if: After(30.0)),
]),
```

Walked by the autopilot:
- **The run:** the climb ends at tick 261, the barrel is picked up at 627, the mission is won at
  751, the same in both versions of the record.
- **Replay:** its recording replays with its digests matched (40 in the first version's run, 15
  in the second's, 900 frames).
- **Captures:** at frames 550 (the barrel there) and 700 (picked up), 0 px run to run and
  between the mesh path and the fallback (`lab-mission550`, `lab-mission700`).
- **Hot reload:** the file edited after the pickup (the return's text and its time) reloaded with
  climb and find done and the barrel kept. The return began again with its new text, and the
  mission was won.
- **Cost:** the evaluator takes 1.2–1.6 µs a tick (6 µs at most), logged at exit as "the
  mission's ticks (µs) over the run".

![The fetch mission at frame 550: the barrel it spawned after the climb, the player heading for it](images/physics-lab-mission.png)

## `drive`: a car (issue #140)

```
cargo run --release -p physics-lab -- --lab drive
```

A car on the lab's floor: Jolt's `VehicleConstraint` with its wheeled controller, through
`forge-physics` (`World::add_vehicle`, `drive`, `wheels`, `engine`). The chassis is a 1200 kg
convex hull of the car's shell with its weight 25 cm low; four wheels of 31 cm on springs of
1.6 Hz (0.55 damped) travelling 30 cm, found by casting a cylinder down, so they ride over edges
a ray would drop through; the front two steer by up to 31° and are driven through a
differential by an engine of 320 N·m up to 6500 rpm and its gearbox; anti-roll bars front and
back. Brakes of 1600 N·m, the handbrake 4000 N·m on the rear wheels. The car and its wheel were
modelled in Blender from code (`assets/blender/car.py`, a hatchback with its wheel arches cut
from the lower body; `assets/models/car.glb`, 100 KB) and drawn as the boat is: the body moves
with the chassis, each wheel is a mover placed where Jolt puts it, turned by its steering and its
roll.

The track: a 14° jump ramp ahead, a slalom of eight barrels to the right, and a wall of 32
crates in four courses at 95 m. **The arrow keys** drive (up the throttle, down the brake and,
once stopped, reverse; left and right steer), **Space** holds the handbrake, **C** lets the
camera go from behind the car. The throttle and the steering are the boat's command (`Steer`)
and the handbrake one of its own (`Handbrake`), so a drive records, replays and goes through
`--net`; `--steer T,S` holds them from the first frame.

![Down the track at tick 300, and turning past the slalom at tick 600](images/physics-lab-drive.png)

A test drives off, turns and replays (the car 10 m on and upright, the same digests the second
time); the lab's test drives the track with a turn, the handbrake and a throttle astern and
replays it. A tick of the track (73 bodies): **0.06 ms** on average, p99 0.16 ms.

## `fly`: an aeroplane (issue #141)

```
cargo run --release -p physics-lab -- --lab fly
```

A light high-wing aeroplane (7.3 m long, 10 m span, 750 kg; `assets/blender/plane.py`,
`assets/models/plane.glb`, 124 KB) on a 520 m runway across a field of grass 40 km wide (5 km
until #148, when its corner showed from the rocket's height). It flies on its surfaces
(`forge_physics::aero`): each wing's half, the tailplane and the fin is a plate in the aeroplane's
frame, and the air past it, from the body's motion and its turning, gives it an
incidence. Its lift follows the thin-wing law (2π a radian) up to the stall near 14°, then falls
to a flat plate's by 20°; its drag is a parasitic part, the drag its lift induces (by its aspect
ratio) and the plate's broadside drag. The elevator, the ailerons and the rudder add to the
incidence of their surface. As in the buoyancy, the incidence is carried by its sine and cosine
taken from the airflow, so the forces are the same bits everywhere. The wing is rigged 2° up with
4° of dihedral (a high wing's effective dihedral), the tailplane 1° down; the propeller pulls
3 kN at full throttle at the nose, and the fuselage and the gear drag besides.

On the ground it rests on the hull of its three wheels, a tail skid and its fuselage, with its
weight just ahead of the main wheels (`Shape::with_center_of_mass_at`); its friction is its
wheels' (0.04), and off its wheels (low and banked or turned over past 45°) it scrapes on the
field with 0.6 of its weight. **W** and **S** open and close the throttle, **the arrows** are the
stick (down pulls the nose up: half of the elevator, all of it with **Shift**; left and right
roll), **A** and **D** the rudder; the camera follows 17 m behind. The controls are a command
(`Fly`), and `--pilot T,E,A,R` holds them from the first frame.

![Down the runway at tick 600, and climbing away at tick 1200](images/physics-lab-fly.png)

With full throttle and the stick 0.4 back it rotates near 24 m/s, lifts off near 30 m/s after
about 300 m, and climbs at 5 m/s; the ailerons roll it at up to about 37° a second, a banked turn
holds its bank and loses height unless the stick comes back, and a full pull from the keys
stalls it (hence half the elevator by default). The lab's test takes off, banks right, climbs
past 20 m and replays to the same digests. A tick of the field: **0.05 ms** on average, p99
0.10 ms.

## `rocket`: a rocket off a pad (issue #148)

```
cargo run --release -p physics-lab -- --lab rocket
cargo run --release -p physics-lab -- --lab rocket --pilot 1,0.1,0,0
```

Step 5's rocket, on a concrete pad in the aeroplane's field.
- **The rocket:** a white body 13.5 m tall with an ogive nose (a lathe), four swept red fins, 3 t
  fuelled, its weight 5 m up its axis. Its meshes weigh their normals 16 times a hard surface's
  in the simplification. With the default weight, the line between its lit and shaded sides
  moved a pixel as the cluster levels changed while it turned, which the owner saw shimmer in
  `--lab space`: 108–138 px a frame changed differently from the full-detail drawing, now 0–15.
- **Its engine:** pushes 50 kN (1.7 times its weight) along its axis from the nozzle.
- **The stick and the roll jets:** the stick swings the engine up to about 6° (thrust vectoring),
  as for an aeroplane pitched up on its tail:
  - pushing tips the nose downrange (−z);
  - the rudder yaws it;
  - jets at the nose roll it, 2 kN·m at full aileron.
- **The air:** the fins are flying surfaces (`forge_physics::aero`, the aeroplane's), so they turn
  it into its wind. Its body drags along its axis and across it.
- **Its controls:** the aeroplane's, from the keys or `--pilot T,E,A,R`, so a flight records,
  replays and goes through `--net`.
- **The camera:** follows from 30 m off its right, its pitch downrange crossing the view.

![On the pad; climbing off it at full throttle, the stick a tenth pushed; pitched over at 6 s and 10 s](images/physics-lab-rocket.png)

The lab's test:
- **On the pad:** the rocket stands untouched.
- **The climb:** at full throttle it climbs 85.68 m in 5 s straight up, where thrust and weight
  alone (½ (T/m − g) t², the drag under 300 N) say 85.71. Jolt's default linear damping had taken
  7 m of it, so the rocket has none: its drag is the air's.
- **The stick:** pushed for a second, it tips the rocket 3.8° downrange, where the fins hold it,
  339 m up at 10 s.
- **The replay:** the flight replays to the same digests.

A tick: **0.04 ms** on average, p99 0.08 ms.

Not yet:
- fuel burning off (Jolt's mass would change in flight);
- the exhaust's flame (it needs particles or an emissive material);
- a spaceship in zero g: `space` below.

## `space`: a spaceship in zero g (issue #150)

```
cargo run --release -p physics-lab -- --lab space
cargo run --release -p physics-lab -- --lab space --pilot 1,0,0,0
```

Step 5's last vehicle: a spaceship in a world with no gravity (`WorldDesc::gravity`) and no air.
It was the rocket until the owner's look of 2026-10-03 ("make the space scene look like space,
and spaceship looks like a more sci-fi spaceship").
- **The sky:** space's, in place of the ground's. The asteroids' starfield
  (`forge_render::Starfield`) draws the stars, the sun's disc and an Earth-like planet low on the
  left under its air (D-023), seen from about 5 600 km up so its oceans, land and clouds show. Its
  nebula is at a quarter of the asteroids' (`Starfield::faint`): the chase camera looks along the
  Milky Way's band, which at full strength lay over everything like a cloudy sky. The sun is
  unfiltered white, from the ship's right. There is no floor and no cloud. The shaded sides take
  space's constant fill, occluded by GTAO: no sky's light, no probes.
- **The ship:** a 16.9 m fighter-shuttle with a 13 m span, modelled in Blender from code
  (`assets/blender/ship.py` → `assets/models/ship.glb`):
  - a faceted hull with a dark canopy and glowing strips along its sides;
  - swept wings with blades turned down at their tips;
  - two engine nacelles and a main engine in the tail;
  - running lights, red and green.
  Its glowing parts are emissive (the glTF reader now takes a material's emission and its
  strength). Its collision is the hull of a coarse shell in the model. Its meshes weigh their
  normals as the rocket's do (#157).
- **Its engines:** 60 kN together along its nose (4 t, 1.5 g). Each flame slides out of its nozzle
  with the throttle, hidden inside it when closed.
- **Its jets:** a flight computer's. The stick asks for a rate of turn (pitch and yaw 0.8 rad/s,
  roll 1.4 rad/s at full stick), and the jets push towards it (150 kN·m per rad/s off, at most
  80 kN·m in pitch and yaw, 60 in roll). Centred, it holds still. These are the aeroplane's
  controls, so a flight records and replays.
- **The crates:** 27 of them float ahead of it in a block (100 kg each, 1.2 m apart).
- **No damping:** the solver damps nothing, not the ship and not the crates. The jets push no
  linear momentum.

So what it tests is momentum:
- the ship must gain exactly what its engines give it;
- when it ploughs through the crates and scatters them, the ship and the crates together must keep
  that momentum.

![At full throttle over the planet, the crates ahead; through them at tick 150; turning and rolling over the planet at half throttle](images/physics-lab-space.png)

The lab's tests:
- **Untouched:** half a second leaves everything where it was.
- **The burn:** 60 kN for 1 s gives 60 000.004 kg·m/s along −z (60 000 by Newton).
- **The crash:** the ship coasts into the block and scatters it, 15 crates leaving at over 1 m/s.
  4 s on, the ship and crates together carry 59 999.973 along −z and 0.001 across: within half a
  part in a million.
- **The replay:** the flight replays to the same digests.
- **The handling:** half the stick to the right rolls it at 0.7 rad/s within 2 s about its nose
  alone, and let go it stops within 1.5 s.

The state log prints the momentum every few seconds (`momentum`). A tick: **0.061 ms** on average,
p99 0.142 ms. Its frame on the GPU: 0.55 ms at 1600 × 900, the starfield and the planet 0.14 ms of
it.

## `break`: a wall, a wrecking ball, a column (issue #142)

```
cargo run --release -p physics-lab -- --lab break
```

Phase 3's step 6, its first part. A wall of 324 bricks (21.5 × 6.5 × 10.25 cm, 2.6 kg) in
running bond, 24 courses on a 3 m run, every brick a body held to the bricks beside it, under it
and over it, and the bottom course to the floor, by mortar: 912 joints, Jolt's fixed constraints
through `World::join_fixed`. After each step the lab reads what every joint carried in it
(`World::joint_loads`, one call) and where its bricks are, and breaks (`World::set_holding`)
the joints that carried more than 2.5 kN or 150 N·m, or whose bricks moved apart by 3 mm or
turned by 1.5° from where they were laid: an iterative solver's joints yield a little under a
blow and pass on less of it than rigid mortar would, so the strain catches the cracks the load
alone misses. The wall's joints take 30 velocity and 10 position iterations of the solver
(Jolt's per-constraint override; the world's 10 and 2 let 24 courses sag and lean); standing,
it settles by under a centimetre at its top in the first half second and goes to sleep. Jolt
saves whether each joint holds, and its impulses, with the world: a broken wall restores, replays
and goes through `--net` like the rest.

A 3 t steel ball (0.45 m) hangs on a 5.5 m chain (a distance joint) from a yellow gantry, held
back 60° by one more joint; **Space** lets it go (then throws balls, as elsewhere), and it meets
the wall at about 7 m/s just past the bottom of its swing. Behind the wall stands a concrete
column (0.4 × 2.4 m, 920 kg), cut ahead of time into 14 pieces: the Voronoi cells of points
spread up it (`forge_geom::fracture`: the column clipped by the planes halfway between each
point and the others, in `f64` without trigonometry, each piece a convex hull in the physics
and a mesh whose cut faces are drawn paler). The pieces wait asleep on a shelf far under the
floor; when a blow changes the column's velocity by more than 1.5 m/s in a step (gravity
aside), they take its place, each with the velocity of its part of the column, and the column
goes to the shelf. Nothing is added or removed from the world while it runs, so the state keeps
its size and its order. `--release N` lets the ball go at frame N (the captures).

![The ball held back, through the wall at tick 85, and at ticks 100 and 300: the hole, the column in pieces](images/physics-lab-break.png)

At tick 300, five seconds on, 412 of the 912 joints are broken: the lower courses and the
ends stand round a ragged breach, the column's pieces lie behind; by tick 600, after the ball's
swings back, 349 joints hold. The tests: a joint carries its load (a beam
of two boxes out of a wall: each joint the weight and the turn it should) and lets go when
broken; a broken joint is mended by a restored state, which then runs to the same bits; a ball
on a chain swings at its length; the cuts keep a box's volume and the Voronoi cells fill the
column without overlap; and the lab's wall stands untouched for two seconds, then breaks under
the ball and replays to the same digests. A tick through the impact (372 bodies, 912 joints):
**0.99 ms** on average, p99 2.0 ms, at most 2.5 ms; the state is 87 KiB.

## `creatures` and `course`: powered ragdolls, skinned (issues #143, #165, #167)

```
cargo run --release -p physics-lab -- --lab creatures
```

Phase 3's step 7: D-012's physics layer, with Phase 7's first step, skinning. The creatures
are ragdolls whose motors drive them to a pose, drawn as bodies that bend at their joints.

**The bodies** (#165) were modelled and animated in Blender from code
(`assets/blender/skinned_creatures.py`, `assets/models/skinned-creatures.glb`, 2.3 MB, of
which 1.4 MB are its textures):
- a 1.8 m artist's mannequin of pale wood with dark joints, standing in an A-pose (with its arms
  straight down they melted into its torso);
- a 1 m dog with a dark nose, ears and paws.

Each is one continuous mesh of 10 000 triangles. Its shapes were joined by a voxel
remesh, smoothed, then decimated. It sits on an armature of eleven bones, named as the old
puppet's parts were, and Blender's bone heat sets the weights. Each kind has a walk and an
idle clip (1 s and 4 s for the mannequin, 0.75 s and 2 s for the dog). `forge-anim` reads and
samples those clips, but the lab does not play them yet.

**Their textures** (#166, D-047) are the model's own, laid by its UVs, so they stay on the
bending bodies:
- **The mannequin** is pale wood, its grain running along each limb, its joints darker and
  varnished (glossier).
- **The dog** has a tan coat whose strands follow its bones, a darker saddle along its back, a
  cream chest, belly and front legs, a dark nose, ears and paws, and glossy black eyes.

They were painted in Blender from code, as procedural materials (the grain and the strands
follow each vertex's nearest bone), and baked by Cycles on the model's smart-projected UVs,
each creature alone. Each has three 512 × 512 PNGs: its base colour, a tangent-space normal
map, and occlusion, roughness and metalness packed in one image, as glTF packs them. The
exporter writes them as the material's glTF textures, and Forge reads them as they are
(`forge_render::material::ModelTextures`):
- **the base colour** times the material's factor;
- **roughness and metalness** per pixel;
- **the occlusion,** which darkens the sky's and the probes' light, not the sun's;
- **the normal map,** whose tangent frame comes from the pixel's derivatives (no tangents are
  stored). On a skinned mesh it is taken in the bind pose and turned with the body by the
  skin's turn at the pixel.

The first step of #166 (b9058b0) projected procedural wood and fur from the bind pose. UVs
replace it. The bind-pose projection stays for projected materials on skinned meshes.

A first bake laid a dark band and a black blob on the dogs' sides: Blender baked the dog's
occlusion with the mannequin standing inside it at the same origin. Each creature now bakes
alone.

**The ragdolls** come from the same file, through `forge-physics` (`World::add_ragdoll`):
- **bodies:** one per bone, the hull of the vertices that bone carries most;
- **joints:** each held to its parent where its bone starts. Ball joints for the shoulders,
  hips, neck, waist, the dog's legs and tail; hinges for the elbows, knees and the dog's lower
  legs. Each joint has its limits, and a part does not collide with its parent.

Every tick, `World::drive_ragdoll` sets each joint's motor to a target:
- the mannequins swing their arms, bend their elbows and turn their heads;
- the dogs wag their tails and nod.

Each creature moves at its own phase, with the angles computed through `forge_core::dmath`, so
they are the same bits everywhere. The motors are springs with a stiffness in N·m per radian:
800 for the mannequin, and 4 000 for the dog's legs, which carry its 45 kg torso. They are not
frequency springs: Jolt scales a frequency spring by the lighter part each joint turns, and
with those the dogs folded under their own weight.

**The skinning** (`crate::skin` in `forge-render`, `shaders/skin.slang`):
- **The mesh:** each creature is a mesh of its own, cooked as one level of clusters, all of them
  roots (`SkinnedMesh::cook`). Every cluster is bounded by the sphere the body stays in
  whatever its pose (its bones laid end to end from the root), and the normal cones are off.
- **The mover:** each creature is drawn by one mover at its root body. Every frame, its
  bodies' transforms, between the last two ticks, become one matrix per joint
  (`MeshletScene::set_skins`). That replaces the puppets' 55 movers with 5.
- **`skin/vertices`:** one workgroup per cluster. It bends each vertex by its four joints and
  writes it into the pool of pages before the culls, so the draws and the shading see the bent
  body like any other mesh.
- **Ray tracing:** the same pass writes the ray tracing's copy of the vertices. `skin/blas` then
  refits each creature's bottom-level structure (`forge_gpu::DynamicBlas`, updated in place)
  before the movers' top-level structure is rebuilt over it, so the shadows bend too. A refit
  keeps the tree built for the rest pose; `FORGE_BLAS_REBUILD=N` builds each mesh's afresh every
  N frames, one mesh a frame in turn (#169). With the creatures fallen in heaps and the camera
  on them (`--limp-at 60 --view=0.0,1.0,3.2,0,-25`, 600 frames) the traces cost the same either
  way (`shadow/trace` 0.123 ms, `gi/probe rays` 0.35–0.37 ms), and the rebuilds add to
  `skin/blas` (0.104 ms refitted; 0.170 ms rebuilding every 16 frames, 0.345 ms every frame), so
  refits only stay the default.
- **Motion vectors:** the pass also writes where the previous frame's joints put each vertex.
  The movers' motion vectors place a skinned pixel by its weights on its triangle, between
  those previous positions, so TAA and DLAA do not smear a swinging arm.
- **Dual quaternions, on request** (#169, D-052): `--dual-quaternion` skins the creatures and
  the gulls by dual quaternions in place of linear blending.
  - Where it shows: a joint that twists keeps its thickness, where the linear blend pinches it.
    A bent joint swells by under 1 %.
  - Comparing the two: `--arm-pose twist` turns the mannequins' left forearm 90° about its
    bone, and `--arm-pose bend` bends their elbow 90°. Both are drawn on top of the pose.
  - The arm's thickness, through the pass's CPU twin: the twisted forearm keeps all of it with
    dual quaternions, and only 75 % at the elbow with linear blending. The bent elbow keeps
    96 % with dual quaternions, against 83 % for linear blending.
  - The cost is the same: `skin/vertices` is 0.008 ms either way.

  ![The mannequin's left forearm twisted 90° (top) and bent 90° (bottom), linear blending on the left and dual quaternions on the right: the linear blend pinches the twisted elbow and folds the bent one's crease](images/lab-dual-quaternion.png)
- **Morph targets and elbow correctives, on request** (#169): a skinned mesh can carry morph
  targets, glTF's or made in code (`SkinnedMesh::cook_morphed`). The skin pass adds them to
  the bind pose by this frame's weights (`MeshletScene::set_morphs`) before the joints move
  the vertex.
  - `--elbow-correctives` gives the mannequins one target per elbow and weighs it by how far
    the elbow bends the hinge's way: 0 straight, 1 at 90°. The lab makes the targets from the
    dual quaternions' bend, brought back into the bind pose through the linear blend's turn at
    each vertex. At their full weight, the linear blend then gives the dual quaternions' elbow
    exactly; a real rig's correctives would be sculpted.
  - The arm's thickness, through the pass's CPU twin
    (`the_elbow_correctives_keep_a_linearly_bent_elbow_s_thickness`): bent 90°, the elbow keeps
    96 % with the corrective, against 83 % for the linear blend alone. Bent 45°, it keeps
    100 % (94 % alone) and swells by 5 % at most.
  - The cost: three mannequins with two targets each are 5094 deltas, and `skin/vertices` goes
    from 0.008 to 0.009 ms. The frame stays at 1.88 ms (`--arm-pose bend`, 60 frames, with
    the correctives and without).

  ![The mannequin's left elbow bent 90°: linear blending alone (left), with the elbow corrective (middle), and dual quaternions (right). The corrective puts back the thickness the linear blend folds away](images/lab-elbow-corrective.png)
- **Eight joints a vertex, on request** (#169): the importer reads glTF's second joint set
  (`JOINTS_1`, `WEIGHTS_1`), and `SkinnedMesh::cook_full` keeps each vertex's four heaviest
  joints in its record and the other four in a second one, which the skin pass adds under either
  blend. A model with a second set gets it (the gulls would). Meshes on four joints read no
  second record.
  - `--slime-eight` puts the slimes on it. Each drawn vertex is weighted on the eight
    soft-body points nearest it, by `(1 − (a / r)²)²` of its angle `a` to each (`r` is the
    ninth's), in place of the three corners of the soft-body triangle under it. Their surface
    then bends smoothly across the soft body's edges, not along them.
  - The sharpest crease about the top, with the top point poked 3 cm out, through the pass's
    CPU twin (`eight_points_a_vertex_smooth_a_poked_drop`): 50.3° on three points, 31.2° on
    eight, against 2.6° at rest.
  - The cost: `skin/vertices` goes from 0.009 to 0.011–0.013 ms with the four slimes on eight
    points (`--view=-0.2,0.5,3.2,0,-12`, frames 60 and 100). The frame is unchanged at 2.25–2.32
    ms.

  ![The blue slime's rim at frame 60, on the three points of its soft-body triangle a vertex (left) and on its eight nearest points (right): the kinks along the soft body's edges smooth out](images/lab-slime-eight.png)

Three mannequins stand on poles, their pelvis held by a joint that lets go past 2 kN or
400 N·m; two dogs stand on their own legs in front.
- **Space** throws balls at them: a dog is shoved and finds its pose again; a mannequin hit
  squarely comes off its pole.
- **↓** lets every motor go: the dogs fold to the ground, bending at every joint, and the
  mannequins hang from their poles. It is a `Limp` command, so it records, replays and goes
  through `--net`.
- **↑** powers them again.
- `--limp-at N` lets them go at frame N (the captures).

![Posed at tick 120; struck by a ball every 50 ticks (the middle mannequin knocked off its pole); limp from tick 60](images/physics-lab-creatures.png)

![The limp dogs at tick 240: legs, neck and tail bent in one skin](images/physics-lab-creatures-limp.png)

**The tests:**
- `forge-anim`: a clip sampled at its keys gives the keys, to the bit; two poses blended and a
  pose blended with itself; the same inputs give the same bits on two threads. The lab's file
  reads as two rigs of eleven joints whose rest pose skins to the identity, and whose clips
  loop.
- `forge-geom`: a skinned glTF keeps its bind pose and its joints; every cluster of a skinned
  cook is a root under the pose sphere, and each cluster vertex carries its own vertex's skin.
- `forge-physics`: an arm on a ball joint and a hinge holds its pose on its motors to a few
  millimetres, hangs when they let go (from a saved world, to the same bits twice), and bends
  its elbow to a target.
- The lab: the creatures stand for two seconds (the mannequins on their poles, the dogs'
  torsos over 45 cm), fold when let go (under 35 cm) and replay to the same digests.

The validation layer, with synchronization validation, reports nothing on either path.

**Costs** with balls thrown (the RTX 5070 Ti at 1080p):
- a tick (55 bodies in five ragdolls): **0.13 ms** on average, p99 0.27 ms;
- `skin/vertices`: **0.005 ms** for 34 000 cluster vertices in 535 clusters;
- `skin/blas`, the five refits: **0.109 ms**;
- `movers/tlas`: 0.050 ms.

**Soft bodies** are bound (2026-10-08): `World::add_soft_body` takes a closed surface of points
and its triangles, makes its edges and bends with Jolt's `CreateConstraints`, and holds its
volume by the pressure inside; `World::soft_body_vertices` reads its points back after a step.
`forge-physics`'s test drops a ball of jelly 0.4 m in radius (66 vertices, 128 triangles, 2 kg,
pressure 400) from 1 m onto a box: after 3 s its lowest vertex is on the floor (0.00 m), its top
at 0.80 m, its volume 1.17 times the one at rest, and a second run gives the same bits.

**The slime** (#179, 2026-10-08; `lab/slime.rs`, `reports/2026-10-08-179/`) sits before the dogs
and hops every 1.25 s, its way turning a quarter each hop. It is a Jolt soft body: a ball 0.3 m
in radius of 258 points and 512 triangles (an octahedron cut three times into four), 2.5 kg,
its edges giving 5·10⁻⁴ m/N and the pressure inside 15 (n R T). It sags to 0.49 m of its
0.6 m where it sits, and squashes and stretches as it lands and leaves. A hop is a velocity
given to all its points (`World::push_soft_body`: 2.8 m/s up, 0.8 m/s along), which lifts its
bottom 0.35 m. It is drawn through the skinned creatures' path with no new pass: its points
are a skinned mesh's 258 joints, the drawn ball is finer (4 098 vertices, the same octahedron
cut twice more), each of its vertices weighted between the three points of the triangle it lies
on, and each point's matrix takes it from its place at rest to where it is between the last two
ticks, turned as the surface's normal there turned. The lab's digest is the same over two runs.

`slime.png`: frames 60 (sitting), 91 (the top of its first hop), 109 (landed) and 166 (its second
hop, away from the camera). With it, the creatures' tick (600 ticks, balls every 50) is
**0.180 ms** (p99 0.27–0.30) against 0.126 ms; on the GPU `skin/vertices` takes 0.006 ms,
`skin/blas` 0.105 ms for the six refits, and the frame 1.44 ms against 1.41 ms.

**The tropical island's slime** (#180, 2026-10-08, the owner's pick; `reports/2026-10-08-180/`):
the slime is now that prototype's, a squat drop of mint jelly with a darker nucleus floating
inside and two tall glossy eyes, seen through. The ball became the island's drop (its underside
flattened to 0.3 of its height, its sides bulging 12 %; 0.36 m tall, 0.67 m wide), held by its
edges (10⁻³ m/N), its bends (5·10⁻² m/N, which keep its surface smooth) and a pressure of 8: it
keeps its shape where it sits and still hops 0.36 m. The eyes (section 1, black and glossy) are
set into the surface, a third of them standing out, each vertex weighted on the soft body's
triangle under it. The nucleus (section 2, the island's 0.42 of the jelly's tint) is weighted on
the four points round the drop's waist, all alike, so it floats as one piece. The jelly is the
renderer's new class (D-051): the floor and the dogs seen through it, bent gently and tinted
mint, a little cloudy, the sun glowing through it.

`slime.png`: frames 60 (sitting), 91 (the top of its first hop), 109 (landed), and frame 60 from
1 m before it (`--view=-0.2,0.5,3.2,0,-12`, also `close.png`). Costs (600 ticks, balls every 50):
the creatures' tick **0.237 ms** (p99 0.35–0.40; the bends cost 0.057 ms), two runs to the same
digest; `shading/jelly` **0.043 ms** in the lab's view, 0.066 ms from 1 m; the frame 1.51 ms.

**The four flavours** (the owner's ask on #180): four slimes now, one in each of the island's
flavours (`slime::FLAVOURS`: mint, blue, pink and yellow, its `slime_tint`), each with its rows:
the jelly (what 0.3 m lets through, 0.25 + 0.75 of the tint, as the island mixed what lies
behind; its cloud the tint), its eyes, and its nucleus (0.42 of the tint). Mint and blue sit
before the dogs, pink and yellow between them; each hops in its own square, the left ones'
turned the other way so each pair keeps apart, every 75 ticks, 19 ticks after the one before
it. `flavours.png`: frames 60, 100 (mint and blue in the air) and 150. Costs (the same run):
the tick **0.285 ms** (p99 0.48), two runs to the same digest; `shading/jelly` 0.097 ms; the
frame 1.58 ms.

**The island's gait** (the owner: its slimes' animation was better). The island's slimes bounce
without pause, a cycle of 1.5 s (their phase at 4.2 rad/s), in the air for half of it on a
gentle arc, squashed wide on the ground and stretched up in the air (1 + 0.2 sin of the phase,
the width going as its inverse square root), a wobble running up the body, and they turn to
face where they go and never roll. Here:
- **The bounce** is the soft body's: at the start of each cycle a hop of 1 m/s up and
  0.55 m/s along under 0.35 of gravity (`SoftBodyDesc::gravity_factor`): 0.15 m up, 0.59 s in
  the air. One cycle in four, drawn at random, it sits and only breathes (half the stretch).
- **Its way** is steered as the island's: a wish drawn at random, pulled home as it strays
  (wholly at 0.35 m), and pushed from every other slime within 1.5 m, the harder the nearer.
  Over 10 s none strays 0.47 m from home and no two come within 0.77 m.
- **Upright**: `World::keep_soft_body_upright` damps its spin as a rigid body's (0.3 a tick)
  and turns it back by 6 rad/s a sine of its tilt (its top point's). Pushed along, a soft body
  that lands is caught by the ground at its bottom and tumbles; the first take rolled the mint
  one onto its back.
- **The look** is laid over the soft body's own squash where it is drawn (`slime::skin`, from
  the island's vertex shader): the body turned to its heading (from its last way to this one
  over the first sixth of the cycle), stretched about its bottom, and each height shifted
  sideways by a wave running up it (0.025 m a metre of height, 5 rad/s).

`gait.png`: frames 180 to 236, 8 frames apart, from before the front pair
(`--view=0.0,0.9,3.9,0,-14`). Costs (the same run): the tick **0.324 ms** (p99 0.52–0.55), two
runs to the same digest; `shading/jelly` 0.106 ms; the frame 1.59 ms.

**The jelly's shadow** (the owner: "make the shadow lighter, like translucent jelly"; D-051). The
sun's shadow rays see through jelly, and one more ray tints the light by the jelly it crossed:
a slime's shadow is a light pool of its own colour, with the nucleus's darker core in it.
`shadow.png`, from above the front pair (`--view=0.0,1.9,4.4,0,-38`), before
on the left and after on the right: frame 80 (yellow in the air) and frame 60 (pink in the
air). Costs (600 ticks, balls every 50, two runs each against the build before): the frame
1.59 → 1.66 ms on the GPU, `shading/standard` 0.194 → 0.234 ms (the tint's ray), `shading/jelly`
0.106 → 0.110 ms; the tick and its digest unchanged.

**The clips through the motors** (#167's first three steps, 2026-10-08; `forge_anim::Player`,
`Inertializer`, `BlendSpace`; `reports/2026-10-08-167/`). The creatures now play their Blender
clips (idle and walk, `assets/blender/skinned_creatures.py`) through their motors, in place of
the waves of sines they swayed with.
- **Playback and switches** (`forge-anim`): a player keeps a clip's phase. A switch between
  clips is inertialized (Bollo, GDC 2016): the difference between where the old clip had each
  joint and where the new one has it, and how fast it was changing, dies away along a quintic
  that ends with no speed and no acceleration. Only the new clip is sampled, never two in a
  cross-fade. A rotation's offset decays as the sine of its half angle, so nothing calls a
  transcendental function (D-016).
- **A blend space** of clips along one parameter: the two around it blended at the same share
  of their cycles, at the blended rate.
- **The clip layer through the physics layer** (`creatures::Motion`): each joint's turn from
  rest, in its parent's frame, re-expressed in the frame its ragdoll joint was built with (the
  twist axis, the plane axis × the twist axis, the plane axis: Jolt's constraint space, set right
  with the course below), is a ball joint's target; a hinge takes its angle
  about the plane axis (`dmath::atan2`). The rest pose gives the pose the ragdoll was built in.
- **The schedule:** each creature idles 6 s, walks 6 s, and so on, at its own phase; each
  switch dies away over 0.4 s. The pose is a function of the tick alone (the switch evaluated
  afresh), so recordings, replays and `--net` rollbacks get the same.
- **The dogs walk:** on their motors alone they tipped over two feet at a time, so their torsos
  are held upright and at height by springs with damping (3 000 N·m a radian, 4 000 N a metre),
  as games hold up powered ragdolls, off when limp. Where a dog faces turns at 0.4 rad a second
  while it walks, so it walked a circle about its spot (now it is held on it, see the course
  below). The mannequins walk on their stands.

What the clips found:
- **The dog's hind legs** fold forward at their lower joint, as hocks do. Their hinges had the
  front legs' range (−1.4 to 0.3 rad), and the walk asked for 0.55; they are now −0.3 to 1.4.
- **Asleep, a powered ragdoll ignored its targets:** through an idle on their stands the
  mannequins went to sleep, and setting targets does not wake a Jolt body. `drive_ragdoll` now
  keeps a powered ragdoll awake (a limp one may still sleep).
- **The stands' limits:** walking loads a stand with up to 2.9 kN and 400 N·m (the legs brush
  the pole), and at 2 kN and 400 N·m every mannequin came off within 20 s. They now break at
  5 kN and 1 kN·m. A thrown ball loads them with about ten times that, and still knocks the
  middle mannequin off in the throw capture.

**Pictures:** `walk.png`, the first mannequin on its stand from the side at 9.25, 9.5, 9.75 and
10 s (a quarter of its walk apart); `dogs.png`, the lab at 2 s (idle), 9.25 s, 21.7 s and
35 s, the dogs walking their circles.

**Tests:**
- `forge-anim`: the decay starts at the offset, ends at rest and never overshoots; a switch
  carries on from the old clip (no frame changes by more than three of the old clip's steps)
  and ends exactly on the new one; a blend space mixes its two clips at one phase, at the blended
  rate; the same playing gives the same bits.
- The lab: the rest pose drives every joint to identity, and the skeleton's parents are the
  ragdoll's; the walks keep each hinge within its limits and bend it; the switch from idle to
  walk turns no joint by more than 0.12 rad a tick; the creatures still stand, fold when limp
  and replay to the same digests.

**Cost:** a tick 0.13 ms (p99 0.22) over 35 s, the clips sampled and the targets made included
(0.12 ms before, without clips, the mannequins asleep).

**Packed clips** (#167's step 5, 2026-10-08; `forge_anim::PackedClip`). ACL's approach (Nicholas
Frechette's Animation Compression Library, Unreal's default) in its simplest form:
- each track's values are reduced to their range and stored on as few bits as keep the skeleton
  within a tolerance: no joint, nor any point 10 cm out along its axes (ACL's virtual vertices),
  strays more than it from where the clip puts it, at the keys, half way between and every
  60th of a second;
- the bits are chosen track by track (3 to 16), each by a binary search against that error;
- a constant track keeps its one value, evenly spaced keys their first time, their step and
  their count;
- a packed track interpolates its keys with the clip's own arithmetic (`sample_keys`, shared),
  so it samples to the same bits every time (D-016).

The lab's four clips at a tenth of a millimetre:

| Clip | Bytes | Packed | Worst error | Bits of the moving tracks | A pose sampled |
|---|---|---|---|---|---|
| mannequin idle | 8 744 | 2 193 (25 %) | 99 µm | 8, 8, 8, 9 | 0.14 → 0.46 µs |
| mannequin walk | 6 112 | 2 264 (37 %) | 99 µm | 7–13 (11 tracks) | 0.18 → 0.61 µs |
| dog idle | 3 964 | 1 204 (30 %) | 71 µm | 7, 9, 10 | 0.12 → 0.38 µs |
| dog walk | 4 816 | 1 780 (37 %) | 97 µm | 7–10 (11 tracks) | 0.18 → 0.53 µs |

Packing takes 17–62 ms a clip. Sampling unpacks two keys a component, three times slower but
under a microsecond a pose. Not yet done: resampling every track evenly (ACL's), packing a
rotation on three components, and the lab playing its clips packed. The tests: the lab's clips
within the tolerance in under half their bytes, a constant track on no bits, the same bits twice.

**IK and a look-at** (#167's step 4, 2026-10-08; `forge_anim::two_bone`, `look_at`,
`FootDown`):
- **Two bones** reaching a target: a hip, a knee and the shin's tip (a point in the knee's frame,
  for skeletons like the lab's without foot joints). The knee is placed by the law of cosines,
  on the side it is bent on, and the two joints are turned by the arcs between their old and new
  directions: square roots only (D-016). Out of reach the leg stretches straight towards the
  target; too near, it folds as far as its bones allow.
- **A look-at:** a joint's forward axis turned towards a point, by at most a given turn.
- **Foot-down:** a foot is down within a height of the ground and comes down again only once it
  has been twice as high: the event D-007's prints will take.
- **In the lab:** each mannequin turns its head towards the nearest dog walking by, by at most
  the turn whose cosine is 0.85 (its neck's cone is 0.6 rad), the look-at applied to the clip's
  pose before it becomes the motors' targets.
- **Tests:** a leg reaches targets in reach, its bones kept to 0.1 mm; it bends its knee on the
  side it was bent and stretches 0.1 m short out of reach; a head turns to a point and stops at
  its limit; a foot comes down once a step.

**The dogs' feet on uneven ground: `--lab course`** (#167, 2026-10-08). A course of two lanes,
0.8 m wide: on the left three steps of 5 cm up (0.5 m runs, drawn as stacked slabs), a landing
at 15 cm and three down; on the right a ramp of 10° (0.175 m over a metre), a landing and a ramp
down. A dog walks each lane up, turns about in its idle, and walks it back, again and again.
The first take (dropped earlier the same day: paws caught on 8 cm edges, dogs thrown on 11°
slopes) turned out to stand on two bugs under it:
- **The dogs walked crabwise.** A joint's frame was laid out as twist, plane, normal; Jolt's
  swing-twist and hinge constraints use twist, plane × twist, plane. A leg's swing fore and aft
  came out sideways, and the dogs walked to their side (their circles on the floor hid it). Set
  right, a hinge takes its angle about z; the test swings a leg forward and finds its target
  about z.
- **The walk clip moonwalked.** The paws were lifted (the lower leg folded) while the swing
  carried them back, and planted while it brought them forward: set right in
  `skinned_creatures.py` (folded while `cos a < 0`), re-exported with Blender 5.2.
- **Knees on their side:** `forge_anim::two_bone_toward` bends the middle joint towards a pole,
  whatever side the pose had it: a nearly straight leg left `two_bone` to pick, and a front knee
  flipped past its hinge's limit (0.3 rad) and the paw never lifted.

Then the course, each tick (`Motion::plant`): each paw is put as high over the ground under it
as the clip has it over the floor, by two-bone IK, the torso held over the paws' mean ground.
A paw the clip moves forward (from 0.05 s before) is swinging: it is put over the highest
ground within 25 cm ahead, and 5 cm higher before a rise, so it comes onto a step from above.
Told swinging by its height, the paw slid into the riser before the clip lifted it; with less
clearance the motors' lag brought it to the edge under the step's top. The torso is guided as
games carry a ragdoll by root motion: held over its lane's line and pushed to the walk's pace
(800 N a metre a second, up to 0.7 m/s, easing to a stop at either end): on its legs alone a
dog walks the floor at that pace but stalled at the first step and on the ramp, its paws on
them without the grip to climb.

On the floor the frames' fix lets the dogs walk 0.7 m/s, 4 m a walk: in `--lab creatures` each
is now held on its spot, which it walks about as it turns.

`course.png`: ticks 375 to 1425 from beside the course (the default view): the ramp's dog on its
landing, the steps' dog climbing, at the top, coming down. **Costs** (600 ticks): the course's
tick 0.095 ms (p99 0.16–0.17), two runs to the same digest; the creatures' 0.285–0.291 ms (0.324
before: the dogs held on their spots). **Tests:** the course stands where `ground_at` says
(rays); a leg swung forward is turned about the plane axis; over 26 s both dogs walk over the
landing and back, never tilting 8° nor sinking, and replay to the same bits; a pole bends a
knee its way (`forge-anim`).

**Foot-down events** (#167's last part, 2026-10-08; `forge_anim::Footfall`,
`creatures::Herd::feel`). D-012's procedural layer emits an event each time a foot comes down,
for D-007's deformation (prints in snow, sand and mud) and for audio's footsteps (D-011). After
each step the lab looks at every dog's paws:
- **A paw's pad:** its lower leg's vertices within 1.5 cm of its lowest, in the bind pose: 64 to
  68 of them, 6 by 8 cm across.
- **Down or up:** the pad's lowest point over the ground. A ray finds the ground under the pad's
  middle among the fixed bodies alone (`World::cast_ray_still`: any other ray from there meets the
  paw's own leg first). `FootDown` calls it down within 2 cm, and up again past 4 cm.
- **The event:** the tick; where the pad met the ground and the ground's normal; which way the
  paw points along the ground; the pad's half sizes (3 by 4 cm); the ground's material (the
  props' names: `lab-floor`, `lab-step`, `lab-dog-ramp`, `lab-landing`); and how hard it presses.
  That is the dog's weight (72 kg, from its parts' hulls, `Shape::mass`) shared among its paws
  down, over the pad's ellipse: 43 to 190 kPa.
- **Drawn:** a dark disc where each of the last 96 footfalls was, flat on the ground's slope
  (`lab-print`): a trail behind each dog in `--lab course` and `--lab creatures`.
- **Saved and restored** with the lab's state (the paws down and the footfalls' count), so a
  rollback or a replay comes down at the same ticks.

Over 26 s on the course each dog's paws come down 58 to 69 times, about four a second while it
walks. **Cost:** the course's tick 0.100 ms (0.095 before: eight rays a tick). **Tests:** on the
course every footfall lies on the ground `ground_at` gives, with the stretch's material and
slope (10° on the ramps), its heading along the ground, its pressure within 30 to 250 kPa; two
runs give the same footfalls; a ray among the fixed bodies passes through a moving one
(`forge-physics`).

**Hit reactions** (Phase 7, 2026-10-24; D-012's strength schedule, `creatures::Reactions`). A blow
weakens what it strikes, and the motors pull it back:
- **A blow:** a moving body striking a part at 0.5 m/s or more, from the contacts each step begins
  (the ground, the stands and a creature's own parts deal none). It lowers the part's strength by
  its impulse `μ v`: 8 N·s takes it to 10 %, which a thrown ball always does. Its parent and
  children lose half as much.
- **Strength** scales the part's joint's stiffness, damping and torque
  (`World::drive_ragdoll_with`). Every part recovers to full over 0.6 s while its clip plays on.
- **A dog's fall:** its balance takes its torso's strength, so a blow there staggers it. A blow of
  20 N·s or more, or its torso tilting past 50°, fells it: it lies slack (2 %) for 1.5 s, then
  rises over 2 s as its strength and balance come back (a hard blow still fells it as it
  rises; let go with ↓, it lies as it is). A thrown ball fells it 5 ticks after
  the throw (its torso 0.57 → 0.20 m); four seconds on it stands at 0.56 m and walks its round.
  The rise is its balance spring pulling it up (about 40 frames), the lab's stand-in for a get-up.
- **Shots** (`--shoot-every N`, from the camera, as `--throw-every` throws): a ray of 100 m; the
  body it meets is pushed by a rifle bullet's 8 N·s at the point met, and a creature's part takes a
  blow of it. One shot is a full blow on a part, short of felling a dog.
  ![The dog felled by a thrown ball](images/lab-dog-fall.png) Frames 280 to 480 at 40 apart: standing,
  struck, lying 2 m back, still down, up, walking (`--lab creatures --fixed-step --throw-every 300
  --view=-1.1,0.75,5.6,0,0`).
- **State:** saved, restored and replayed with the lab's.
- **Measured:** a ball thrown at the middle mannequin's chest deals 2 blows, the first 5 ticks
  after the throw, its weakest part at 0.10. Every part is back to full two seconds on. A run
  restored mid-recovery keeps the unbroken run's digests, and the same throw gives the same world.
- **The captures:** `lab-creatures-throw240` changed, accepted: the struck mannequin, knocked off
  its stand, lies with its arms otherwise (3 555 px, ꟻLIP mean 0.004). The other herd captures
  are 0 px; a dog walking by deals no blow there.
- **Patents:** `research/hit-reactions.md`. The technique is in EA's expired US 7,403,202 B1. A clip
  is never switched or chosen by the hit, and a part's mass never changed, which the live claims
  read would need.

## `flyer`: gulls on their wings (issue #184)

Phase 3's step 7 ends with a flyer. `physics-lab --lab flyer`: three gulls circle the lab 8 m up,
a third of a turn apart, the camera behind the first (C lets it go).

- **The model:** `assets/blender/bird.py` builds a gull with the creatures' helpers
  (`skinned_creatures.py`): one continuous body (3 000 vertices) on seven bones (the body, the
  head, the tail, each wing's arm and hand), 1.3 m across, its feathers baked (white, grey
  wings, black tips with a white mirror, a yellow bill with its red spot). Two clips: a beat of
  1/3 s (the wings 0.75 rad up and down, twisting with the beat, the hands most and folding on
  the way up) and a glide of 2 s.
- **Flight from the wings:** each gull is one Jolt body of 0.75 kg. Each tick its clip's pose
  places five flying surfaces (`forge_physics::aero`): each arm and each hand, and the tail. The
  air past each is the body's motion plus the surface's own beat, from where the pose had it a
  tick before. So a beating wing pulls the gull on, a held one only carries it, and no thrust is
  scripted. Over a beat at 10 m/s the wings lift 6 to 7 N and pull 0.2 N; held, they drag.
- **Guided, as the dogs are** (D-012): a balance torque holds each gull to the attitude of its
  flight. It faces the way it flies, its wings meeting the air 0.1 rad over their rigging (more
  when it is low, divided by the bank's cosine), and it banks to turn onto its circuit (25 m
  round): its lift turns it. Holding a pitch against the horizon instead, it sank until its
  wings stalled. It beats its wings when low or slow and glides when high and fast; a switch
  dies away over 0.3 s (inertialized) and waits for the beat's top.
- **Saved and restored** with the lab's state: each gull's clip and when it started.

Over 60 s each gull keeps 5.5 to 10.6 m up and 21 to 44 m from the middle (its turns are wider
than its circuit), beating 86 % of the time. The three fly the same flight turned a third of a
turn apart. **Costs:** a tick 0.048 ms (p99 0.11) for the three; the frame 1.44 ms at 1600 × 900.
**Tests:** a beat pulls the gull on where the same pose held drags it, and a glide carries
about its weight; over 60 s the gulls keep their height and circuit, and replay to the bit.

Left: the gulls are as alike as their flights; a turn of the head or the tail that steers,
landing and taking off, and the wind (`Air::wind`).

## `yard`: footprints and wheel tracks in sand, mud and snow (issues #185 to #189, #191 to #194)

Phase 3's materials step starts here: D-007's deformable layer, which what touches the ground
writes into and the renderer draws. `physics-lab --lab yard`: the course's two dogs walk their
lanes over beds of damp sand, mud and fresh snow (2.4 m by 1.25 m each), standing on them and
sinking into their prints, turn about past the snow and come back. Beside them the drive lab's car
crosses its own beds of the three (2.4 m by 3 m each) from the snow on an autopilot, 3 m/s down
its lane, stops in its sand, pulls away hard, its front wheels spinning and digging in, and
stops past the sand. The arrow keys take the car over as in `--lab drive` (the
autopilot drives again when they are let go), C follows it. A low sun (26°) lies across the
beds.

- **The layer** (`forge_physics::deform`): a bed is a grid of its material's thickness over the
  floor, a point every centimetre under the dogs (30 000 a bed) and every 2 cm under the car
  (18 000), thinning to nothing over its last 6 cm. A material's rules: its depth, the least a
  press leaves, how firm it is (the pressure that would sink a pad a metre), the share of what a
  pad pushes out that is packed under it, and the steepest slope it stands at.

  | | depth | sinks under 100 kPa | packed | stands at |
  |---|---|---|---|---|
  | damp sand | 3 cm | 2.5 cm (4 MPa/m) | 25 % | 45° |
  | mud | 5 cm | 4 cm (2.5 MPa/m) | 5 %: its water does not compress | 56° |
  | fresh snow | 6 cm | 50 cm (0.2 MPa/m): through to the floor, 4 mm left | 85 % | 72° |

- **A press:** a pad, an ellipse with a rounded sole, sinks as deep as its pressure sinks it
  below the surface under its middle. What is not packed is heaped in a ring past the pad's
  edge, highest halfway out. Then the print and its rim slump: passes moving a quarter of each
  drop past the material's slope down to the lower neighbour, worked out from a copy so the
  order does not matter, until nothing moves more than 0.1 mm (64 passes at most). No
  transcendental function, so the same presses leave the same bits everywhere.
- **Footfalls:** each of #167's foot-down events (where, the pad's size and heading, the
  pressure) that lands on a bed presses its pad. The disc prints of #167 are drawn only where a
  footfall is not on a bed.
- **Wheels** (#186): `World::wheel_contacts` gives each wheel touching the ground its contact,
  its normal, the way it rolls and its load (the suspension's impulse over the step). Each tick
  each wheel on a bed presses its tyre's patch at its load's pressure over the tyre's 20 by 14 cm (some 105
  kPa), swept back along its own travel over the step, so the rut runs on unbroken and its
  berms rise beside it only. A press per tick at the contact alone left a chain of separate
  stamps with lumps heaped between them; and the contact Jolt finds may lie anywhere across a
  flat tyre's width, 18 cm from one tick to the next, so the patch is pressed under the wheel's
  middle.
- **The car's beds are ground** (#187): each is a Jolt height field of every other point of its
  layer (4 cm), in a layer of its own that only vehicles' wheels feel, edited in place
  (`Shape::height_field_editable`, `World::set_heights`) wherever a sample moved over a
  millimetre, box by box (a wheel's own). Jolt's saved state holds no shape, so a restore or a
  reset gives the grounds their layers whole. So the car rides on the layer and sinks into the
  ruts it presses. Its wheels find the ground with a ray down from their middles
  (`VehicleDesc::ray_wheels`, #188): a cylinder cast caught on the ruts' walls (their normals
  tipped 30–40° sideways in the mud, the walls coarsened by the ground's 4 cm), and how the car
  crossed hung on it. A press sinks to the material's depth less its pressure over its
  stiffness, wherever it lands, so a wheel standing still sinks no further; a wheel presses with
  its share of the car's weight, not its load this step, which swung as the car rocked and made
  its ruts and berms rise and fall in waves. A wheel's press is flat across its tread (2 cm wider
  than the tyre each side) and along its heading follows a round 30 % wider than the wheel's, as
  far ahead as it meets the material, from where the wheel was at the step's start to where it
  will be at the next one's end, and at least 4 cm ahead (#189). Its rim spreads three half
  widths beside the rut, each step's fading past its stretch's ends so the steps blend into one
  berm, smoothed in the band where this press heaps it before the slump (five passes moving an
  eighth of each difference between neighbours; not the rut, its walls' tops or the tread): heaped
  a step at a time, it stood in ridges a step apart that a low sun striped.
- **Treads** (#188, #193): a wheel's press lays its tyre's tread (`deform::Tread`) along the
  ground where it rolled, fixed to the ground by its position along the path, so step after step
  and the wheel after it press the same tread. The car's is a road tyre's (`Tread::Grooves`,
  #193): three grooves 2.5 cm wide across its 20 cm, their middles 5 cm apart, its ribs pressing
  5 mm, so the grooves stand as lines down its ruts; a spinning tyre leaves them too, running
  along its way. It had a tractor's chevron lugs (`Tread::Lugs`, 9 mm deep every 8 cm, #188),
  which the car's smooth tyres could not have left. The tread goes into the layer's relief, drawn
  with its thickness but no part of it: in the thickness the wheels caught on the lugs and the
  slump wore them away. Never under half the least: where the ruts reach the floor (the snow) a
  lug cut through it in patches, so the tread shows there 2 mm deep.
- **Spinning and digging in** (#191): `World::wheel_spins` gives each wheel's spin (Jolt's), and
  its slip is how much faster its tread runs over the ground than it travels along it. Past
  0.3 m/s a wheel digs (`Layer::dig`): it tears 4 mm from under its patch's middle for each
  metre it slips, down to the material's least, its hole's floor following its round along its
  travel (30 % wider than the wheel, as its press), and throws all of it the way its tread slides,
  a heap from the hole's end out to 60 cm, highest a third of the way, then slumped. (Its lugs
  faded as it slipped, until the grooves of #193.) A flat hole slumped to 45° walls, which a wheel
  on a ray meets as a 45° slope under its middle: it needed a grip of 1 to climb out and stayed
  in, digging. Faster digging (7 mm a metre slipped and more) leaves the car in its holes for
  good: from 5–8 cm down, a round's climb asks more grip than the sand's 0.63. The car's front
  wheels drive through an open differential, so the one with less grip spins: at the start on
  the floor, and in the mud and the sand as it crosses (to 7 m/s past its 1.9). The car's sand
  is deep for it: 12 cm, a wheel's 105 kPa sinking 4 cm (2.6 MPa/m), so a spinning wheel has
  sand to dig (in 3 cm, pressed to its least, there was none). The autopilot stops there, all
  four wheels on it, and pulls away at full throttle after a second: the front treads run up to
  21 m/s past the car, which bogs down at 0.3 m/s for most of a second as they dig 2.4 cm below
  the ruts and throw the sand back, then claws out and is at 2.3 m/s past the sand. In the deep
  mud a standing car would never pull away (its grip moves it less than a quarter of its
  weight, which ploughing that mud takes), so it stops in the sand.
- **Spray** (#192): each wheel slipping past 0.3 m/s on a bed throws grains of it (#107's splash
  particles, a new kind: `SplashSource::Thrown`), 300 a second for each m/s it slips, from behind
  its contact, back the way its tread slides, rising at 34° and leaning out of its arch (under
  the body they would go through it), at 15 to 50 % of its slip and at most 6 m/s (3.4 m and 60 cm
  up at the most), with the wheel's own velocity. A grain is a lump of 4 to 12 mm (mud's clods 6
  to 18, snow's 5 to 14), coloured as its bed (5:6:5 bits of the colour's square root in its
  flags), lit as a Lambertian sphere (two thirds of a surface facing the sun times the sphere's
  phase law, from the angle between the sun and the camera seen from it, through the shadow ray,
  and the sky's light), falling with little drag (a terminal speed of 15 m/s), gone where it
  lands on its bed's top; no foam, no rings. Visual only: what a wheel moves is its dig's. The
  yard's car floored in its sand throws some 3 000 grains at once; the splashes' passes take
  0.013 ms of the frame. The yard makes the splashes without water, on the sea's clock.
- **Slowed:** each wheel in a ground is held back against its travel, at its contact, by its
  load times 0.6 · √(z / 2r), z how far it sank below the untouched layer (a rigid wheel's entry
  angle, softened for a tyre); and each ground grips as its material does against the floor's
  0.2 (damp sand 0.4, snow 0.2, mud 0.15). The car's mud is a deep puddle: 15 cm of soft mud
  (1 MPa/m, walls at 40°, half of what a tyre pushes out water squeezed away), thinning over its
  last 25 cm, which a wheel's 105 kPa sinks 10.5 cm. On the autopilot (3 m/s, throttle at most
  0.6) the car keeps its pace through the snow and slows from 2.9 to 1.25 m/s in the mud (1.5
  before its spinning front wheel tore at it, #191).
- **The dogs stand on their beds** (#194): their IK plants each paw on the bed's top under it
  (its thickness, `yard::top`) and the torso is held over the paws' mean, so a dog steps onto
  the untouched material and sinks into the print its footfall presses; a paw comes down over
  that top and is up again only once it rises twice the height over the floor under it, else a
  paw standing in its print, below the top beside it, stayed down across a bed (its footfalls
  came at the beds' edges alone). The physics does not see these beds: Jolt height fields at the
  point every centimetre a pad needs made a tick 0.6 ms dearer for the paws' contacts, and with
  them the dogs went their own way after a restore. A field set region by region is not the one
  set whole from the same samples (Jolt re-encodes the blocks beside a region from what they
  held), and a field whose blocks are not a power of two each way has blocks padding its tree
  that a body beside it meets (an assert).
- **Before #194 the dogs walked on the floor** under their beds, their paws through the snow.
- **Drawn by displacement:** a bed is a flat grid mesh cooked as a skinned mesh of one joint
  whose clusters keep their own bounds, grown by 40 cm (`SkinnedMesh::cook_displaced`). The skin
  pass gained height fields (`MeshletSceneBuilder::add_displaced_mesh`,
  `MeshletScene::set_fields`): it raises each vertex by the layer under it and turns its normal
  to the layer's slopes, this frame's heights and the frame before's (for the motion vectors),
  into the pool and the ray tracing's copy, whose structure is refitted. So the prints take the
  sun's shadows. The heights go up when a bed changed, and once more after (the frame before's
  then match): 584 KB, 160 KB a frame on average over the run. The resolve turns a displaced
  mesh's normal map onto the raised surface's normal: built about the bind pose's normal, flat
  up, the relief was lost under it.
- **Saved, digested and reset** with the lab: every height to the bit, and the car's grounds as
  Jolt holds them (#191). They lag their beds by up to a millimetre, so grounds rebuilt from the
  beds on a restore put a car standing on them a fraction off its saved run: a save taken with
  the car spinning in its sand went its own way within a second. The autopilot times its stop
  in the sand from the run's start, the tick of the last reset, saved and digested with the lab
  (#195): the clock runs on through a reset (recordings need it), and timed by it the car
  crossed its sand without stopping on every run after the first.

Over 26 s the dogs press 38 footfalls into their sand, 51 into their mud and 70 into their
snow (16, 16 and 18 on the floor before #194, which missed most steps). The prints are 1.2 cm deep in the sand, 1.9 cm in the mud (as deep as its 56° walls let a
3 cm pad's print be), and through to the 4 mm left over the floor in the snow. The car's ruts
reach the floor in its snow; in its deep sand they sink 4 cm, 6.4 cm where it spun; in its deep
mud 10.5 cm, their berms 2 to 3 cm over it, their flanks stepping under 1 mm a point (12 cm
walls, ridged at 2.4 mm a point, before #189), its tread's chevrons in their floors. It crosses
at 2.9 m/s on the floor and 1.25 m/s at its slowest in the mud. **Costs:** a tick 0.27 ms over
1 200 (p99 0.79–0.85; 0.22 before #191's stop and spin in the sand), most of it while the car
is on its beds, against the course's 0.100: its four presses (0.2–0.3 ms a tick while it is on
its beds), its spinning wheels' digs, Jolt's height fields set again (0.1 ms) and its wheels'
rays; `skin/vertices` 0.022 ms
for 206 000 vertices, `skin/blas` 0.128 ms for the dogs', the car's and the beds' structures;
the frame 1.90 ms at 1600 × 900. **Tests:** a pad sinks by its pressure and never through the
base, and pressing again where it stands sinks no further; sand heaps what it does not pack,
snow packs most, and mud heaps the highest rim; sand slumps to its slope and snow holds steeper
walls; a rolling wheel ploughs one unbroken rut with berms beside it; a treaded wheel leaves its
lugs a pitch apart where they touched, the ground under them smooth; a spinning wheel digs its
hole and throws it behind, nothing made or lost, a wheel's hole round along its travel; the
same pads leave the same bits; a car's wheels carry its weight where they touch and roll ahead;
a crate sinks where its height field is lowered under it; a displaced ground's clusters keep
their own spheres; the yard's dogs print their three beds and the car ruts its three, slowed in
the mud and sunk 9 cm and more into it, its mud berms low and even and its snow ruts' walls even
(#188, #189), stopped in its sand and pulled away hard, its front treads running over 5 m/s
past it and its holes 2 cm and more below its ruts (#191), replayed to the bit; a saved yard
restores its prints and treads, a reset clears them, and a recording replays to the same
digests, also from a save taken while the car spins in its sand; after a reset the car stops in
its sand again and spins out (#195).

The layer round the player on the island is done (#197, `docs/demos/island.md`, "The sand round
the walker"). Left: finer treads on finer beds, the weather refilling it, water pooling in the prints, the dogs' beds felt by the physics, a
spray's grains landing on the beds as material, the sound of each, and a print shaped as the paw
is.

## `materials`: physics reads the material row (issue #203)

Phase 3's materials (D-007's one record): the first step of the `materials-yard` demo ("walk
from brick to wood to sand to snow to an ice lake; footprints, slipping, sound and wetness change
from one table"). Until now every body's friction and restitution were set by hand in each
scene, nothing read `forge_core::material::PhysicsLayer`, and the walker set its velocity outright,
so it could not slip.

**The table** (`city-blocks`' `traction.rs` since #216, `ROWS`): a row per material, its physical layer and its
tags. Friction is each material's against itself.

| Row | Static | Dynamic | Restitution | Density | Tags |
|---|---|---|---|---|---|
| brick | 0.7 | 0.6 | 0.4 | 1 900 | |
| wood | 0.5 | 0.4 | 0.45 | 600 | flammable |
| sand (dry) | 0.6 | 0.5 | 0.05 | 1 600 | deformable |
| snow (packed) | 0.3 | 0.2 | 0.1 | 400 | deformable, slippery |
| ice (wet, near melting) | 0.05 | 0.02 | 0.6 | 917 | slippery |
| the walker's sole (rubber) | 0.9 | 0.8 | 0.5 | 1 100 | |

- **Pairs combine as Jolt combines them:** friction by the geometric mean, restitution by the
  larger.
- **Jolt holds one friction coefficient a body,** so the bodies take the dynamic one.
- **The drawn rows carry the same physics and tags:** `CityMaterials` builds the patches' rows
  from the table, looking like the lab's brick, planks, sand (paler), snow and the stock ice.

**The scene.** Five patches 4 m by 6 m lie along +z: brick, wood, sand, snow, then three of ice.
- **A ramp** of each patch's material stands beside it at 20°, a wooden crate resting on it.
- **A ball** with no bounce of its own falls from 2 m onto each patch, so the patch's
  restitution is the pair's.
- **The walker** crosses on its autopilot at 3 m/s and stops walking once on the ice.
- **Its grip:** on a ground with a row, its feet change its speed by at most the pair friction
  of its sole and the ground times g each second (`materials::traction`, `Player::tick`'s
  `traction`). A ground without a row is gripped at once as before, so `walk` is unchanged.
  Since #206 the island's walker grips the island's ground through its rows
  (`docs/demos/island.md`, "The walker's grip on the island's ground").

![The patches at tick 60: the crates holding on brick, wood and sand, sliding off the snow's and the ice's ramps, the balls bouncing; at tick 800 the walker at rest where it slid on the ice](images/lab-materials.png)

**Measured against the rows** (the log's "the materials, measured against their rows"):

| Patch | Crate's pair μ | Crate down the ramp, m/s² (rows: g (sin 20° − μ cos 20°)) | Ball's bounce, m (rows: e² × 2 m) |
|---|---|---|---|
| brick | 0.490 | 0.01 (0, holds) | 0.325 (0.320) |
| wood | 0.400 | 0.01 (0, holds) | 0.408 (0.405) |
| sand | 0.447 | 0.01 (0, holds) | 0.010 (0.005) |
| snow | 0.283 | 0.78 (0.75) | 0.027 (0.020) |
| ice | 0.089 | 2.60 (2.53) | 0.710 (0.720) |

- **The crates:** measured over the first half second, down the slope only. The sliding ones run
  3–4 % ahead of the textbook value, which is Jolt's friction model.
- **The walker:** from 3 m/s on the ice (its sole's pair μ 0.126) it slides 3.60 m, against
  v² / (2 μ g) = 3.63 m.
- **The test** (`the_materials_rows_hold_and_slide_the_crates_and_the_walker_slides_on_ice`): the
  slide within 5 %, the crates on brick, wood and sand still, those on snow and ice more than a
  metre down, and a recording of 900 ticks replayed to the same digests.

**Footprints (#205).** The walker's boots now print the sand and the snow:
- **The beds:** each of the two patches carries a deformable bed (`yard::Bed`) a centimetre in
  from its edges, at 2 cm. The sand is the island's dry sand (#197) and the snow the yard's
  fresh snow. A bed lies on its patch as the yard's lie on the floor (`Bed::base`, its ground
  just under the patch's top) and is drawn with the patch's row through the skinned group.
  Flush with the patch, its prints sank under the patch's own top, which hid them. A strip
  1.6 m wide drew its bevel as a hard line beside the way.
- **The stride:** the island walker's (#196), now `island_walk::Stride`, shared with the lab's
  player. A footfall every 0.45 + 0.15 m per m/s, 10 cm either side of the way in turn, presses
  the island's boot (5 × 13 cm half sizes, 70 kg) into the bed under it: 2.2 cm in the sand,
  the snow down to its least.
- **Replays:** the stride is saved and digested with the world, and a reset rebuilds the
  scene's own beds.
- **The light:** the yard's raking sun, so the prints show.
- **The test** also finds over a hundred points of each bed pressed (the sand by 1.5 cm or more,
  the snow by 4 cm), all within 30 cm of the way.

![The walker's prints: in the sand at tick 360 (above), in the snow at tick 520 (below)](images/lab-materials-prints.png)

**Not yet:**
- the walker's first step at the static friction;
- the rows' sounds (Phase 6 has no mixer yet);
- wetness and frost from the weather;
- a per-triangle material on the island's ground (Jolt's materials on height fields), so the
  island's walker reads the beach's sand and the grass's grip.

## `flood`: a dam break (issue #144)

```
cargo run --release -p physics-lab -- --lab flood
```

Phase 3's step 8, its first part: D-009's middle tier of water, the authoritative column model,
which the server runs and the clients predict like the rest. `forge_physics::shallow` keeps a
column of water on each cell of a grid and the water's velocities on the faces between cells,
after Matthias Müller-Fischer's height-field water (GDC 2008): each step the velocities are
carried along by themselves, the water flows through each face at its velocity times the depth
it leaves, each cell's outflow scaled so that it never gives more than it holds, and the slope
of the surface speeds the faces up; a face into a cell whose bed stands over the water carries
nothing. Two first-order fixes made its fronts run: a still face is traced back along the
velocity of the water arriving at it, and a dry cell the water runs into passes its speed on.
The volume is kept to the rounding and no column goes below zero; it is `f32` sums, products
and floors in a fixed order, saved, restored and digested with the world.

The scene: a basin 48 m by 24 m walled in concrete, a cell every 25 cm (192 × 96), a reservoir
2 m deep behind a red gate at its upper end, four concrete blocks and a brick hut downstream;
18 crates, 12 barrels and 9 logs, two thirds afloat behind the gate and a third lying on the
dry floor beyond it. **Space** (or `--release N`) lifts the gate: the water runs down the basin,
white where it is fast, round the blocks and the hut, and carries what floats; the buoyancy is
the sea's (#138) with the pool's surface and its flow in place of the waves (fresh water,
1000 kg/m³). **Enter** fills the reservoir again.

The water is drawn by the island's water pass as fresh water, a pool (#144): each frame the
lab hands the renderer its columns' surface, depth and velocity (`WaterSurface::set_pool`, 295
KB), two triangles between each four samples at the surface, faded in over the last 3 cm of
depth so its edge thins to nothing. A dry sample stands at its bed, so the front thins onto the
floor. Where its bed is the top of a block, the hut, a wall or the gate, it stands instead at
the water beside it, so the water runs on level into the obstacle, hidden there. Before
2026-10-03 the water climbed the obstacle's side in one cell, a grey sheet over the hut's lower
half (the owner's report). The rivers' shading (`fresh_water`) gives it the scene seen
through it, the sky and sun on it, its ripples carried on its flow and white water past 2 m/s.
The scene draws no sea (`WaterSurface::set_sea`).

![Before the gate lifts; the water running out at tick 75 and 150; spread round the blocks at tick 300](images/physics-lab-flood.png)

The tests: a dam break in a channel keeps its volume and never a negative depth; it follows
Ritter's solution where the dam stood (a depth of 4⁄9 of the reservoir's within 5 % and ⅔ √(g h₀)
within 10 %) and its front runs 3.25 m in the first second (Ritter's tip runs 6.3 m; a
first-order scheme lags where the water thins to nothing); a saved pool runs on to the same
bits; still water floats a box at its level. The lab's flood keeps its reservoir behind the
shut gate, then in four seconds puts a third of it down the basin, every drop kept, carries what
floats more than 5 m on, and replays to the same digests. A tick (18 432 cells in two half
steps, 39 floaters): **0.86 ms** on average, p99 1.1 ms. The GPU's own shallow-water layer
shadowing the model near the player, and particles for splashes, come next.

**What floats pushes the water aside (#151, two-way coupling).** The water no longer only pushes
what floats. After Müller-Fischer's height-field water (GDC 2008), as the column model already is:
- **The thickness:** each tick, each floater's volume under the water (its buoyancy over ρg) is
  spread as a thickness over the wet cells of its footprint (`Pool::displace`). The footprint is
  three quarters of its hull's reach round its centre of mass: a crate's about its side, a log's
  wider than the log.
- **The slopes:** that thickness adds to the surface the water's slopes see. The water flows out
  from under a body and rises round it: a body set down sends out a ring, and one carried along
  pushes water ahead of it.
- **The volume:** the depths keep it; the thickness is not water.
- **Buoyancy:** a body afloat reads the same surface, so at rest it sees the level it would have
  without it and sinks no deeper.
- **The state:** the thickness is saved with the pool, so a run still replays to the bit.

Each tick now pushes what floats by the water as it stands, then lets the water be pushed aside,
then steps the water.

The new test: 0.4 m³ set at once into still water 1 m deep in a 10 m square, over a footprint
0.6 m round.
- **The ring:** 1.6 m out, it rises over 5 mm within the second.
- **The volume:** kept.
- **Settled:** 40 s on, the water under the body is 0.6 m deep, and its surface and the far water's
  stand level, 4 mm over the first (0.4 m³ over 100 m²).

The lab's flood still carries what floats more than 5 m on and replays.

A tick: **1.12 ms**, against 0.90 for the same run before (measured the same day). The new order
alone gives 1.00 ms, so much of the rest is the floaters moving differently, more of them
jostling.

### The GPU's finer layer (issue #162)

What is drawn is now a finer grid on the GPU, `forge_render::ShallowLayer`
(`shaders/shallow.slang`), as D-044 planned: the heightfield stays authoritative and the GPU
adds detail near the player. `--no-gpu-water` draws the columns themselves.
- **The grid:** 768 × 384 cells of 6.25 cm, four a column's side, over the whole basin
  (12.4 MiB).
- **The scheme:** the column model's, ported pass for pass (advect, the share each cell can
  give, the depths, the front and the slopes), each tick in two steps (`--gpu-water-substeps`).
  Each pass writes what it does not read, with no atomics: three runs and the serial frame give
  the same image.
- **Shadowing:** once a frame, each block of 4 × 4 fine cells moves a quarter of the way to its
  column's depth (the same amount on each, so the column's volume is what moves), and each fine
  face a quarter of the way to the columns' velocity there (`--gpu-water-rate`). What floats
  is taken between the columns bilinearly. Nothing reads the layer back: buoyancy, the replay
  and the network stay on the columns.
- **How close it stays,** before each frame's pull: the volume to the columns' to the litre
  (both keep theirs), a wet column's fine cells 4–8 mm from its depth on average, at most 11–21 cm
  at the front.
- **The look:** the water curls round a floating crate where the columns cut a square hole, and
  the patches pushed aside round the barrels round off.

![The flood at tick 120, close: the columns drawn (left), the GPU's layer (right)](images/physics-lab-flood-gpu.png)

**Its cost,** at 1600 × 900: the frame 1.41 → 1.71 ms of GPU. The layer's passes take
0.15 ms (`shallow/front` 0.041, `shallow/apply` 0.039, `shallow/advect` 0.030,
`shallow/give` 0.028, the pull and the samples 0.018), and the surface's draw 0.050 → 0.119 ms
for sixteen times the quads; the rest is the passes' latency. Four steps a tick cost
0.78 ms in all for the same gaps.

**Splashes where the columns fail (#162's step 2).** Each column whose water runs at 1.5 m/s or
more is a source of the splashes' ballistic drops (`forge_render::WaterSplashes`, #107):
- **its front:** the column ahead along the flow is dry; a bow moving with the water;
- **an obstacle:** the column ahead is a wall, the gate's foot, a block or the hut, or the
  basin's edge; a bow moving against the water, so its spray goes up and back.

Each is a column wide and long, and its spray follows its Froude number (1.1–2.3 at the dam
break's front: a fringe, and fans past 1.5). They are found on the CPU from the authoritative
columns, each column's seed its own, so a replay splashes alike; their drops are visual only
and take no water from the columns (D-044 had them take and give it back; at a few litres
against the basin's 468 m³ it is left out). The dam break keeps up to about a hundred sources,
2 652 drops over its first four seconds, 972 alive at most. Three runs and the serial frame
give the same image. The drops are millimetres across, so a few metres off they read as a veil
over the front and where it strikes a block.

**Foam where the drops land** (#107's polish, the same night): a drop that falls back into its
water, or ends within 30 cm over it, adds foam to its cell of a field round the camera
(`splashes/foam`, 256 × 256 cells of 25 cm, `shaders/splash_foam.slang`).
- **The field:** whole units added atomically, so the sum is the same in any order. Each cell
  fades by e every 3 s and is cleared as it comes into the window, which scrolls with the camera
  without a copy.
- **The look:** the fresh water (the pool, the lakes, the rivers) whitens by it through its own
  foam's look, fully at four drops a cell, 80 % at most.
- **At the dam break:** a soft white along the front and round what it carries, 21 000 px apart
  from `--no-splashes` at the close view. Repeatable on the serial frame as on the async one.
- **The cost:** the fade 0.002 ms, and `water/surface` 0.124 → 0.152 ms on the GPU's layer
  (four loads a fragment).

**Left:** a window round the player for the island, and the run-up against a block (a thin
sheet of water up its face, in the columns too) to look at.

## `tank`, `tank-bench`, `tank-hole`, `tank-blocks`: a dam break in a glass tank (issue #156)

```
cargo run --release -p physics-lab -- --lab tank
cargo run --release -p physics-lab -- --lab tank-bench
cargo run --release -p physics-lab -- --lab tank-hole
cargo run --release -p physics-lab -- --lab tank-blocks
```

D-044's first milestone, after the owner's answers of 2026-10-03: the water is particles on a
grid, simulated and drawn on the GPU (`forge_render::liquid`, `shaders/liquid.slang`,
`shaders/liquid_draw.slang`), visual and lab-only.

**The scene.** A tank 1.6 m long, 0.6 m tall and 0.6 m deep inside, on a table, with 0.4 m of
water behind a red gate 60 cm from its left end. The owner asked for it larger than the first
1.0 × 0.6 × 0.5 m, with the same depth behind the gate, so 1.8 times the water. **Space** (or
`--release N`) lifts the gate at 3 m/s. The water runs out along the floor, climbs the far wall
to the rim, falls back, sloshes and settles. `tank-bench` is the same tank as a bench to tune by
(the owner's ask, after Sebastian Lague's fluid videos):
- no glass, frame or table to see;
- a floor of 10 cm squares in four tints, a darker line every metre, to read distances off;
- a plain violet background and the sun alone;
- the water tinted teal (`LiquidLook::tinted`) so its depth and motion show.

`r.show.liquid` (look, speed, landing; the keys 1, 2 and 3 before D-069's key map) switches between
the water as it looks, its **speed view** and its
**landing view** (`--liquid-view speed` or `landing` to start in one):
- **The speed view:** the surface matte, coloured by how fast the water flows, blue when still,
  through cyan and white, to orange at 3 m/s, as Lague colours his particles.
- **The landing view:** each pixel of water coloured by where its bent ray lands:
  - green: on a surface the camera sees;
  - red: on one it does not;
  - blue: on the sky;
  - yellow: trapped, mirrored to and fro;
  - grey: not bent.

`tank-hole` is the owner's second tank: the gate fixed, with a round hole 8 cm across through it,
low in its middle (its centre 12 cm over the floor), shut by a steel shutter on its dry side.
**Space** slides the shutter up at 2 m/s and the water jets out through the hole into the empty
side. The reservoir drains until both sides stand level, 152 mm.

`tank-blocks` puts concrete blocks in the dam break's way: the owner asked for water "correct
round the obstacles", where the column model of `flood` stuck above the level and glitched.
- **The blocks:** a 10 cm cube in the channel's middle 25 cm past the gate, then two posts 5 cm
  square and 30 cm tall, 15 cm in from each side.
- **What happens:** the wave wraps the cube and runs over it, climbs the posts and splits on
  them. It comes back off the far wall over all three and settles round them.

![The blocks in the tank: the wave wrapping the cube and climbing the near post, the water coming back off the far wall over the posts, and settled round them](images/physics-lab-tank-blocks.png)

**How the liquid takes a block** (`LiquidTank::obstacles`, up to eight boxes):
- **In the solver:** the cells whose centres lie inside a block are solid, as the gate's are, and
  their faces' velocities are 0. A particle that would end inside one stops a hundredth of a cell
  outside the face it crossed. One already inside leaves by the nearest face that is not against
  the glass.
- **In the drawing:** the density field is smoothed with the solids left out (the gate's too). So
  the water meets a block full, as it meets the glass, rather than thinning into a gutter round
  it. A ray bent through the water stops at the block's mesh, as it does at the gate. The
  surface's normal takes its gradient on one side only where the other side's sample falls in a
  solid.
  - **The gate it fixed** (the owner's report of 2026-10-03, two screenshots: the red gate
    shredded into strips with white streaks, "inside the water itself the light should not
    bend"). The field dropped to nothing in the gate's cells, a false surface a cell in front of
    it. Rays under the water crossed it as if leaving the water, bent, and mirrored the sky at
    grazing angles. Now the field reaches the gate whole, and rays meet the gate before any
    surface.
  - **The waterline against it:** with the field carried into the gate, the normal's samples on
    the gate's side read its cells, and the surface tilted into the gate in its last cell or two.
    That showed as a white band, the sky mirrored, along the gate's waterline.
  - **What remains:** the floor just behind a block, which the block hides from the camera, is
    seen through the water by rays bent down steeply. It is shaded plainly (as the hidden
    landings below are), a smooth fringe a little lighter than the textured floor round it.
- **The level it settles at:** 151.0 to 151.3 mm, against the 151.8 its volume gives with the
  blocks taking their share. That is the same 0.6 mm short as the plain tank.
- **Two faults found on the way:**
  - **Trapped rays:** a ray mirrored under the surface at a grazing angle started from just
    above it, met the surface again at once, and went to and fro on the spot until it ran out of
    crossings. In thin water round the blocks, that showed as dark speckles; it now starts back
    in the water.
  - **A lost device:** with a `continue` in the smoothing's loop, the GPU lost the device as the
    water reached the cube, though nothing read the pass's output. A weight of 0 in its place
    works; the fault was not pinned down further.

![The gate seen from just over the still water: shredded under the surface before; whole, with a white band along its waterline, once the field reached it; and with the normal taken on the water's side](images/physics-lab-tank-gate.png)

`--lab tank --fixed-step --view=-0.45,1.3,0.05,-90,-20`, frame 60.

**The solver** (APIC on a MAC grid, Jiang et al. 2015):
- **The particles:** 589 824, eight a cell, on a 1.25 cm grid (128 × 48 × 48 cells). That spends
  the owner's budget of answer 3 (~640 000, "bigger or finer") on the larger tank;
  `--liquid-cell 0.01` gives 1.15 million.
- **The substeps:** four of 1/240 s per tick of the lab's, with the gate's height and speed each.
- **The transfers:** trilinear weights, the affine vector per component. The faces' sums are
  64-bit fixed-point atomics (the weight and the momentum packed in one add), so a run replays to
  the same bits.
- **The pressure:** 32 red-black Gauss–Seidel sweeps with over-relaxation 1.7, warm-started
  from the last substep. The still water starts at its hydrostatic pressure.
- **The volume:** each cell's density, against a full cell's, is the particles' crowding. The
  particles move down its gradient, a quarter of it undone a substep, inside the water only
  (the surface's part-full cells are left alone). A cell against the glass expects an eighth
  less per solid side.
- **Gravity:** `--liquid-gravity x,y,z`, 9.81 m/s² down by default. At `0,0,0` the block floats
  where it stands: there is no surface tension yet.

**What it took to be still.**
- **The volume correction as a velocity:** first written as Ten Minute Physics writes it, a target
  for the pressure's divergence. Still water then shook itself apart in half a second (the
  owner's report: "it's always moving for no reason"). The correction went into the particles'
  velocity every substep, a spring with nothing to damp it. As a move it adds no energy: the still
  water stays at rest to the bit (rms speed 0.000 m/s over 540 ticks).
- **Correcting crowding only:** water that splashed apart settled 20 % high, its sparse cells
  holding their volume like full ones.
- **Tiled pressure sweeps:** sweeps in groupshared tiles, 8 cells a side, cost a third as much.
  They left errors on the tiles' edges that kept the water sloshing (0.4 m/s rms after 12 s,
  against 0.05), so they were dropped.

**The drawing.**
- **The density field:** the particles' density, smoothed twice by a 3 × 3 × 3 binomial, with
  4-cell bricks of its least and most to skip air and the water's inside.
- **The march:** each pixel's ray through the glass (Fresnel's reflection, its tint), into the
  water where the density crosses one half. There it is bent by Snell's law, with Fresnel's share
  mirrored (the sky, the sun's highlight).
- **Through the water:** absorbed and scattered along its path (pure water by default), out through
  the surface or the glass. Past the critical angle it is mirrored whole and marched on: a side
  wall seen at a slant mirrors the inside.
- **Where it lands:** the bent ray is traced against the scene's ray-tracing structures, the static
  one and the movers' (the gate, the shutter). Inside the tank it stops at the first surface it
  meets, the gate or anything later put in the water.
  - **Seen by the camera:** where the depth at that point's pixel shows that point (within 3 cm,
    plus 2 % of its distance), it takes the screen's colour there.
  - **Hidden:** where something nearer hides it, it is shaded as the glass's mirror rays shade
    theirs. That means its material's plain colour (its texture's average), in the sun with its
    shadow traced, and in the sky. An example is the reservoir's floor behind the gate, seen from
    the gate's dry side.
  - **Meeting nothing:** it takes the sky.
  - **The search it replaced:** a march over the screen against the depth (the owner's report of
    2026-10-03, three screenshots: "the side reflections are very bugged. it bugs from above as
    well"). It missed the surfaces a ray grazed between two of its steps, which gave sawtooth
    edges, and it could not see what something nearer hid. There it took the last place it saw,
    which gave the gate's red on the floor behind it and speckled panes.
- **The normal:** the density's gradient over two cells either way, smoother than the particles'
  noise. Next to the gate or a block, it uses only the water's side.
- **Under the water:** each ray starts on the near plane, so a camera crossing the surface sees
  the water below the line its near plane cuts and the air above, with a thin dark waterline
  on the lens between them (`--view=-0.6,1.212,0.05,-90,-3` puts the camera's eye at the
  reservoir's surface). The side walls seen at a slant mirror the inside whole, as an aquarium's
  glass does.
  - **The hatching it had:** the side walls first showed a hatching there. A straight ray stopped
    where the depth put the scene, and when that lay beyond the tank, the stop was the far pane
    itself, measured from the camera. The march measured the same pane from the ray's own
    point. Which came first was rounding's call, pixel by pixel, and a ray called stopped never
    bent. The depth now stops a straight ray only when what it shows stands inside the tank.
- **Moving water over hard edges:** through fast water the scene's shadow edges show a fine
  stair-step. The scene behind the water is the frame's own, before TAA smooths it: its shadows'
  edges are sharp and aliased each frame, and soft only once TAA has averaged the sun's disc. The
  water bends that image differently every frame, so TAA cannot average it (with no reactive
  mask at all the stairs stay).
  - **Fixed:** the copy of the scene behind the water now has a TAA of its own
    (`liquid/scene TAA`, 0.079 ms at 1600 × 900), with the frame's jitter and motion vectors
    and its own history, so the water bends an anti-aliased scene. Through moving water, the
    posts' sides and the shadows' edges were hatched and jagged; they are now smooth.
    `--no-behind-taa` shows the old way. Since D-070 (2026-10-18) that TAA is an FSR of its own
    (`liquid/scene FSR …`), and the flag is `--no-behind-aa`.
  - **The fine comb left after that** on the gate's shadow through the water (frame 90 of
    `lab-tank90`) is gone since the sun's shadows are denoised (D-049): the edge is now a smooth
    penumbra in each frame, not eight points of the sun's disc for TAA to average. At four
    times the size it matches a 2 × 2 supersampled frame (2026-10-07).
- **The floor:** the floor's glass lies on the table and mirrors nothing.
- **For TAA:** a reactive mask where the surface moves (at most half, at 3 m/s), zero elsewhere.
  Until 2026-10-07 the mask's clear read its width from the wrong push constant and cleared
  nothing. Outside the water TAA then took whatever the transient memory held as its reactive
  weight. With the default layout that memory held zeros, so the captures did not change.
  With `--no-behind-taa` and SIGMA, the mask landed on the sun's penumbra instead, and the
  whole frame outside the water turned to noise.
- **At the glass:** the field goes on into the glass and the floor as it stands beside them (air
  only over the open top). Ending it at the glass turned the surface's normal into the pane, and
  rays through a pane into thin water came out speckled.
- **White water:** each particle carries the air it holds, taken in where fast water meets the air
  (over 1.5 m/s) and where it is stopped hard (over 60 m/s²). It loses it as the bubbles rise
  and burst, over the liquid's `foam_life`, splatted to the cells once a frame and drawn as
  white scattering, in the water and in the spray. Fresh water's bubbles burst in a fraction of a
  second (0.3 s, `--liquid-foam`): it whitens only where the jet plunges and where it slams
  into a wall. The owner: "foam on clear, non salt water does not make too much sense". A sea
  water's foam, held by salt and surfactants, is a longer life; 0 is none.

![The glass tank as the wave climbs the far wall; the bench as the gate lifts and as the wave climbs the far wall](images/physics-lab-tank.png)

**The checks** (fixed step, `--liquid-log N` prints the line every N ticks):
- **The particles:** none lost.
- **The still water:** at rest to the bit before the gate lifts (rms and greatest speed 0.000 m/s).
- **The pressure's residual:** the line's `residual` is the outflow the last substep's solve left
  in the liquid cells, as a share of what it had to undo, and `residual_max` the worst cell's,
  m/s. The 32 sweeps leave 0.7 to 6 % in the dam break (2.4 % on average over ticks 60 to 240),
  0.03 m/s at worst.
- **The settled level:** 149.4 mm nine seconds after the gate lifts, against the 150.0 mm its volume
  gives over the whole floor. D-044's check asks within 2 mm. The column model of `flood` fails it.
- **The replays:** three runs give the same digests at all 100 logged ticks (every 6, 600 frames).
- **The front:** from the gate to the far wall (0.98 m) in 0.47 s; between ticks 42 and 54 it
  runs 3.0 m/s, three quarters of Ritter's 2√(g h₀) = 3.96 m/s for a dam removed at once (this
  gate lifts at 3 m/s, letting the water go over a tenth of a second).
- **The hole's outflow** (`tank-hole`): the reservoir falls 23.8 mm/s in the first second, 8.6
  litres a second through 50 cm² under a head of 0.265 m: a discharge coefficient of 0.75. A
  sharp-edged hole's is about 0.6; at 6.4 cells across the jet's contraction past the hole is
  under-resolved. Both sides stand level at 152 mm in the end (25 mm apart after 14 s).

![The holed tank as the jet leaves the hole and as the water slams into the far wall, white for a moment; the bench in the speed view as the wave climbs the far wall](images/physics-lab-tank-hole.png)

**The cost** on the RTX 5070 Ti, 1600 × 900, on the async compute queue (600 frames):

| Zone | `tank` (ms a frame) | `tank-hole` | `tank`, unsorted |
|---|---|---|---|
| `liquid/sort` | 0.24 | 0.21 | |
| `liquid/p2g` | 1.15 | 1.10 | 2.02 |
| `liquid/pressure` | 1.18 | 1.15 | 1.16 |
| `liquid/g2p` | 0.32 | 0.33 | 1.13 |
| `liquid/faces`, `cells`, `project`, `clear`, `foam` | 0.14 | 0.14 | 0.15 |
| `liquid/draw` (graphics) | 0.20 | 0.21 | 0.21 |

That makes 3.0 ms of simulation: more than D-044's 2.5 ms estimate for 190 000 particles
(answer 4: to be found by trying).
- **The sort:** the particles go by cell into a second buffer once a frame, a counting sort:
  places taken by atomics, the counts scanned in groupshared blocks. Unsorted, the dam break
  mixed them: neighbours in the buffer stopped being neighbours in the tank, and the sums to the
  grid and the gathers back missed the cache (4.5 ms in all).
- **Determinism:** the places within a cell come from the atomics, in no fixed order, which the
  physics does not mind (the grid's sums are integers, the rest per particle). The digest is
  now over the particles' states whatever their order: runs still replay to it, and async and
  serial draw the same.
- **Where the time could go next:**
  - the pressure in fewer passes: below, the multigrid tried for it;
  - a workgroup's sums gathered in groupshared memory before the atomics.

**The pressure as a multigrid** (`--liquid-cycles N`, opt-in; after McAdams et al. 2010):
- **The levels:** each half as fine as the last: 128 × 48 × 48 cells, then 64 × 24 × 24 and
  32 × 12 × 12 in passes of their own. Below that, 16 × 6 × 6 down to 4 × 2 × 2 run in one
  workgroup, in 30 KB of groupshared memory.
- **A V-cycle:** `--liquid-smooth` red-black sweeps on each level, its residual to the next
  coarser one (a coarse cell is air where any of its eight is), then each level corrected by the
  coarser one's answer, trilinear, and smoothed again.

It is not the default. In the dam break, against the sweeps (ms a frame: `liquid/pressure`,
`restrict`, `prolong` and `coarse` together):

| Pressure solve | Residual, mean of ticks 60–240 | Worst cell, m/s | Still water | ms |
|---|---|---|---|---|
| 32 sweeps, ω 1.7 (default) | 2.4 % | 0.03 | at rest | 1.27 |
| 128 sweeps | 0.13 % | 0.0002 | | 4.94 |
| V(2,2), a cycle a substep | 3.5 % | 0.41 | sinks 5 mm and sloshes | 0.75 |
| V(3,3), a cycle | 2.6 % | 0.62 | at rest | 1.02 |
| V(4,4), a cycle | 1.9 % | 0.32 | at rest | 1.24 |
| V(2,2), two cycles | 1.0 % | 0.14 | at rest | 1.54 |

- **Why it is not the default:** with two sweeps a level and one cycle a substep, the still
  water's residual grows eightfold a tick from the first. The mode lies at the free surface,
  which the coarse levels place up to a coarse cell off; McAdams et al. use their V-cycle as
  conjugate gradients' preconditioner, not alone. With three sweeps the water stays still and
  the cycle saves a fifth of the sweeps' time. But that is one sweep from diverging, and its
  worst cell is 20 times the sweeps'. Over-relaxing the smoothing (ω 1.3 or 1.6) makes it
  worse.
- **What it doesn't change:** nine seconds on, every variant settles at 149.4 mm, and all slosh
  alike after 12 s (0.16 to 0.18 m/s rms).
- **Where its time goes:**
  - **A pass costs about 4.6 µs whatever its size:** level 0's 147 000 threads or level 1's
    18 000. That is a launch, a chain of dependent loads and a drain. 32 sweeps are 64 such
    passes a substep, and a V(2,2) cycle 21.
  - **The single workgroup's coarse levels take 72 µs a substep:** about 60 phases between
    barriers on one multiprocessor.
- **What would make it pay:** fewer passes that each smooth more, such as sweeps inside
  groupshared tiles. On their own, the tiles' edges left errors that kept the water sloshing
  (above); within a multigrid, the coarse levels correct exactly those.

## `room`: a plain room to measure sharpness by (issue #159)

```
cargo run --release -p physics-lab -- --lab room
cargo run --release -p sharpness -- capture.png --edge 712,600,48,96 --edge 764,434,24,36
```

The owner's report of 2026-10-03: "I feel like the image is always a bit blurry of fuzzy, never
clear and neat as it should ... we can start with a very simple environment, simple geometry. in
a room with a simple light source and find where it's getting blurry or fuzzy."

**The scene.**
- **The room:** 8 × 10 m, white matte walls on three sides, open to the sky above, and a floor of
  black and white squares (12.5 cm, a test texture of their own).
- **The light:** the sun alone, white, with no sky light (the bench's constant fill).
- **The targets:** three black squares on the back wall, 8 m from the camera's start, and a
  fourth on a white board 2.5 m away. Each is turned 5° off the pixel grid.
  - They are flat colour, so their edges' softness is the pipeline's own: the raster, TAA,
    bloom, the tone curve.
  - The floor seen at a slant is the textures' filtering.

**The measure:** `tools/sharpness`, the slanted-edge method (ISO 12233, after Burns 2000).
- Each `--edge` is a rectangle round one edge. The tool fits the edge's line and bins every
  pixel's distance from it at a quarter of a pixel, which gives the edge's profile.
- From the profile it gives the 10–90 % rise in pixels and the MTF, the contrast left at each
  spatial frequency in cycles per pixel.
- An ideal pixel, the light averaged over its square, rises over 0.8 px and keeps half its
  contrast at 0.60 cycles a pixel (MTF50).
- `--rcas STOPS` sharpens the capture first as AMD's FidelityFX RCAS would, a preview of a
  sharpening pass.
- At 1600 × 900 from the start view, the four edges of the board's square are
  `712,600,48,96`, `750,555,96,48`, `840,590,48,96` and `760,682,96,48`; the middle wall
  square's are `764,434,24,36` and `780,414,36,24`.

**Two options to measure with.**
- `--pan SPEED` slides the camera sideways at that many metres per second. Started SPEED metres
  to the left (`--view=-2,1.5,3,0,0` for 2 m/s), frame 60 lands on the still view.
- `--dlaa` anti-aliases with NVIDIA's DLAA in place of TAA in a scripted run too. Since D-045
  DLAA is the default of an interactive run where it runs (the Streamline SDK in
  `streamline-sdk/`, an RTX GPU); `--no-dlaa` keeps to TAA.

**What it found** (MTF50 in cycles a pixel, the board's left and right edges and the wall
square's left; frame 60, TAA's history full):

| | Still | Panning 0.5 m/s | Panning 2 m/s |
|---|---|---|---|
| An ideal pixel | 0.60 | 0.60 | 0.60 |
| TAA (today's) | 0.54 | 0.30–0.38 | 0.30–0.33 |
| No TAA | over 1 (a hard, aliased step) | over 1 | over 1 |
| DLAA | 0.60–0.61 | 0.41–0.44 | 0.43–0.48 |

- **A still image is sharp.** TAA's edges are within a tenth of an ideal pixel's. The edges along
  the motion keep 0.56–0.59 in every pan.
- **Moving, it is not.** The edges across the motion lose half their contrast at 0.25 cycles a
  pixel and nearly all of it at 0.5. That is TAA's history, resampled each frame where the motion
  is a fraction of a pixel and blended for about ten frames.
  - At whole-pixel motion it stays sharp. At 0.7469 m/s the wall's squares move exactly 1 px a
    frame: 0.551, against 0.544 still.
  - With the jitter frozen it is just as soft (0.29–0.33). It follows the history's weight: at a
    blend of 0.3 it is 0.37–0.39, at 0.6 it is 0.56–0.60, and at 1 the edges are sharp and
    aliased.
  - The history's filter hardly matters. A 16-tap Catmull-Rom and a Lanczos-2 give the same as
    today's five taps; a Lanczos-3 (36 taps) gives 0.35–0.375.
  - Clipping and the motion term of the blend are not the cause: without either it is a little
    softer.
- **DLAA** is an ideal pixel's sharpness still, and keeps about 40 % more than TAA in motion. It
  costs 0.48 ms at 1600 × 900, against TAA's resolve at 0.055.
- **A sharpening pass** (RCAS, previewed on the captures): at 1 stop it brings the still image's
  contrast at 0.25 c/px from 0.85 to 0.99 without halos. Panning, at 0.5 stop, 0.62–0.67 becomes
  0.83–0.87. The finest detail lost in motion stays lost.
- **Bloom** at 4 % blurs nothing but lifts the black squares by a fifth (0.032 to 0.026 linear
  without it): less contrast.
- **The tone curve:** the black squares show as follows, in sRGB codes against a white wall at
  0.63–0.69:
  - AgX, the default: 0.20–0.23, a milky grey;
  - ACES: 0.07–0.09;
  - neutral: 0.07–0.09.

  A sunlit white wall shows short of white under all three at EV 15. AgX's lifted blacks are
  much of the "not clear" look in a still image.

What to do about it: D-045, accepted. The first two steps are done.

**DLAA by default where it runs**, in an interactive run (`--no-dlaa` for TAA; T cycles DLAA,
TAA sharpened, TAA plain and off). A scripted run (`--frames`) kept to TAA unless `--dlaa`:
two runs of the city under DLAA differed by up to 3 codes. Since D-070 (2026-10-18) every run
draws with DLAA, the captures included. The difference was Forge's shading, deterministic since
#277 and #281. DLAA's display pass now mixes in bloom as TAA's resolve does (the black
squares' level is the same under both). Panning at 2 m/s, its MTF50 is 0.43–0.48 against
sharpened TAA's 0.37–0.40, and at 0.25 c/px 0.79–0.82 against 0.83–0.87. It costs 0.46 ms
for the DLSS pass at 1600 × 900, and 0.02 for the display pass.

**TAA sharpened** (`--rcas STOPS`, half a stop by default; `--no-rcas`; removed with TAA by D-070,
2026-10-18). A pass after the resolve sharpens the display's signal (sRGB-encoded, or PQ)
with FidelityFX RCAS. The MTF at 0.25 c/px, the three edges (over 1 is an overshoot, a halo):

| RCAS | Still | Panning 0.5 m/s | Panning 2 m/s |
|---|---|---|---|
| none | 0.85–0.86 | 0.62–0.73 | 0.62–0.67 |
| 1.5 stops | 0.94–0.95 | 0.70–0.80 | 0.70–0.74 |
| 1 stop | 0.99–1.00 | 0.73–0.83 | 0.74–0.78 |
| **half a stop** | 1.08–1.09 | 0.83–0.91 | 0.83–0.87 |
| 0 (the strongest) | 1.32–1.35 | 1.08–1.16 | 1.08–1.11 |

- **The MTF50:** half a stop takes it to 0.60–0.62 still, an ideal pixel's (DLAA's 0.60–0.61),
  and to 0.37–0.40 panning at 2 m/s, against 0.30–0.33 unsharpened (DLAA's 0.43–0.48).
- **Why half a stop:** it gives back about 60 % of the contrast the moving edges lose, against a
  third at 1 stop. The still edges overshoot by 9 %, a halo too faint to see; at 0 stops it
  shows as a light line.
- **What it costs:**
  - 0.073 ms for the pass at 1600 × 900, less the 0.009 the resolve saves (`docs/PROFILE.md`).
  - What changes from frame to frame changes a little more. The city's view from frame 120 to
    121 differs by a ꟻLIP mean of 0.0085 against 0.0078, and 1172 pixels over 0.1 against 833.
- **Matching the preview:** the GPU pass gives the numbers `tools/sharpness --rcas` predicted from
  the captures.

**A Lanczos-3 history** (by default; `--taa-catmull-rom` for the five bilinear fetches before
it; removed with TAA by D-070). TAA's history is resampled through 36 texels. Still, nothing changes (a still camera
samples it at the pixels' centres). Moving, with the sharpening:

| History | Panning 0.5 m/s, MTF50 (at 0.25 c/px) | Panning 2 m/s |
|---|---|---|
| Catmull-Rom | 0.36–0.43 (0.83–0.91) | 0.37–0.40 (0.83–0.87) |
| **Lanczos-3** | 0.42–0.47 (0.92–0.97) | 0.42–0.44 (0.92–0.95) |
| DLAA, for comparison | | 0.43–0.48 (0.79–0.82) |

It costs 0.03 ms (the resolve 0.047 → 0.077 ms at 1600 × 900). No ringing shows: the history
is clipped to the neighbourhood after it is sampled.

**SSAA 2 × 2 for screenshots** (`--ssaa`, every demo): the shell hands the demo a frame twice the
window's width and height and takes each window pixel as the mean of its four, in linear light.
TAA and the sharpening still run, at the larger size.
- **Sharpness:** MTF50 0.67–0.70 still and 0.60–0.66 panning at 2 m/s, an ideal pixel's even in
  motion (TAA with everything above: 0.42–0.44; DLAA 0.43–0.48).
- **Cost:** the city's frame 2.4 → 5.1 ms at 1600 × 900, and 0.02 ms for the filter. So it is for
  captures and stills, not play.
- Not with the off-screen HDR mode (it says so and draws at the window's size).

**AgX with more contrast** (`--tonemap agx-punchy`, in G's cycle after AgX): Wrensch's "punchy"
look, a power of 1.35 and saturation 1.4 between AgX's sigmoid and its outset. The black squares
show at sRGB 0.055–0.08, against AgX's 0.20–0.23 and ACES's 0.07–0.09. The sunlit white wall
shows at 0.55, against 0.67. AgX stayed the default (the owner's answer 3) until 2026-10-10:
shown the planet under both, the owner chose the punchy look a stop brighter, and every demo but
the ballad draws with it since (`--tonemap agx --ev100 15 --exposure-compensation 0` for the old
look).

![The sharpness room from its start view; below, the board square's left edge enlarged four times: TAA still, TAA panning at 2 m/s, DLAA panning at 2 m/s, TAA panning with RCAS at half a stop](images/physics-lab-room.png)

## `dominoes`: a run that ends the same (issue #146)

```
cargo run --release -p physics-lab -- --lab dominoes
```

The first of the advanced tests the plan suggests ("a domino run that ends the same on two
machines"). 300 wooden dominoes (64 × 32 × 8 cm, 650 kg/m³) stand on a spiral from 3 m out to
8 m, 40 cm apart along it (five eighths of their height), placed and turned through
`forge_core::dmath`, so the run starts from the same bits everywhere. **Space** (or `--release
N`) tips the first. The fall runs round the spiral at about 2.5 m/s, six dominoes a second,
and the last is down at tick 2 940, 49 s on; the dominoes fall asleep where they lie.

![Standing; the fall a turn in at tick 900, two turns at 1800; all down at tick 3000](images/physics-lab-dominoes.png)

What it tests is the solver's determinism over a long chain of cause and effect, thousands of
contacts made and broken in turn, where one bit off anywhere would show at the end: the lab's
test runs the fall out (none falls untouched for a second; pushed, all 300 are down within 50 s)
and replays it from its recording to the same 25 digests; `--net` runs it through a server and a
client. That the world's hash does not depend on the workers, on a save and restore, or on the
platform is the pile's test (#136, Windows and Linux in CI). A tick: **0.21 ms** on average, p99
0.38 ms (332 bodies, those falling and fallen awake until the run is over).

## `bridge`: a convoy on a bridge that gives way (issue #147)

```
cargo run --release -p physics-lab -- --lab bridge
```

The second advanced test ("a bridge collapsing under a convoy"), where the car (#140) meets the
joints that break (#142). The bridge:
- **The deck:** 16 timber panels (4.4 m × 1 m × 12 cm, 600 kg/m³) spanning a 16 m gap between
  two banks 4 m high.
- **Its joints:** each panel is joined to the next, and the end ones to the banks, by fixed
  joints that break as the wall's mortar does.
  - That rule is now shared code (`lab/bonds.rs`): a joint breaks on its load (here 120 kN or
    78 kN·m) or its strain (12 mm or 1.3°), and Jolt saves whether each holds.
  - The panels settle under their own weight for five seconds as the scene is built: laid without
    their load, the joints swing past their load at rest on the way (93 kN·m against 55).
- **The convoy:** four of the track's cars wait on the near bank, held where they stand.
  - **Space** (or `--release N`) lets them go.
  - An autopilot keeps each on the middle line (against its offset and heading) at 4 m/s.
  - It stops each past a line on the far bank, or at once behind a car that went down.

The empty deck carries 55 kN·m at its worst joint. It holds the first car (up to 71 kN·m) and gives
way about 4.7 s after the cars set off, when the second is on it too:
1. the far bank's joint goes first;
2. the deck swings down from the near bank with both cars on it;
3. then the rest of its joints break as it lands.

The two cars behind stop on the near bank, the third 2 m short of the edge.

![The first car on the deck; the second on it too, the deck sagging; falling; in the gap, the two behind stopped](images/physics-lab-bridge.png)

The lab's test checks the deck standing for a second untouched with the cars held. Then it lets
them go and checks, ten seconds on:
- most of the joints broken (16 of 17 at the time of writing);
- two cars down and none across;
- the run replayed from its recording to the same digests.

The wall's and the track's images did not change with the shared code (0 px). A tick: **0.11 ms**
on average, p99 0.23 ms, max 0.34 ms (52 bodies, 4 vehicles).

## `tug`: a tug-of-war over the network (issue #149)

```
cargo run --release -p physics-lab -- --lab tug --net 100
```

The third advanced test ("a networked tug-of-war on one crate at 100 ms"): the netcode (#137) on
a body two players fight over.

**The game:**
- A 200 kg sled sits on the floor (friction 0.4, 785 N to start it moving) between two ropes, on
  the middle of three lines 3 m apart.
- Each team pulls along its rope with up to 2 kN: the left team as player 0 (this player) says,
  the right as player 1, each with a `Pull` command.
- The pulls are held in the world's state like the other controls, so they are saved, restored and
  digested with it.
- Both start holding at half. Once the sled's middle is over a line, that team has won and both let
  go.

**Locally:** ← pulls with all the left team's strength and → eases to a fifth, against a right
team that holds.

**Over `--net 100`:** the right team is the bot, pulling hard and easing off to 0.3 every 1.5 s.
This player's client predicts the sled, but learns of each change of the bot's a link late:
- every snapshot after one disagrees with the client's prediction (the pulls are in the digest,
  and so is where the sled went);
- the client goes back to the server's state and runs the ticks since again.

Holding at half, this player loses: the sled is over the right line by tick 300.

![Both holding; the bot pulling hard, the sled on its way right at tick 200; over the right line at 300; still there at 600, the game over](images/physics-lab-tug.png)

`--net 100`, 600 ticks, this player holding:

| | |
|---|---|
| snapshots taken by this player's client | 99: 93 predicted to the bit, 6 corrected (one for each change of the bot's pull), 84 ticks run again |
| a correction (the state restored, 14 ticks run again) | at most 0.55 ms |
| a tick: the server and the two clients | mean 0.12 ms, p99 0.30 ms, max 0.66 ms |
| commands taken by the server | the bot's 6, none late |
| bytes down to a client | 6.0 KB a snapshot (one sled), 60 KB/s |

The lab's tests:
- **Locally:** a second with both teams holding leaves the sled on the middle line. The left team
  pulling with all its strength (2 000 N against 1 000 and the friction) wins within 3 s, and the
  run replays to the same digests.
- **Over the lossy link:** this player eases and then pulls harder while the bot changes its pull
  six times. The server takes all eight commands in time, the client corrects at least six times,
  and it ends where the server is, to the bit.

## `models`: models made by others (issue #170, D-048)

The Khronos glTF sample assets, to compare Forge's renderings with Khronos's and to test the
importer and the materials on models Forge did not make. They are not in the repository:

```
tools/fetch-assets.sh                    # the open models, CC0 or CC-BY 4.0, 72 MB
tools/fetch-assets.sh --reference-only   # also Sponza (CryEngine Limited License), 53 MB
physics-lab --lab models                 # each on a plinth
physics-lab --lab models --model Fox     # one alone, framed as its Khronos screenshot
```

`assets/external.tsv` pins every file to one commit of the Khronos repository, with its size
and SHA-256. The script checks each file and keeps those already there. The models land in
`assets/external/`, which git ignores, with each one's `LICENSE.md`.

**For the labs only:**
- Nothing that ships reads `assets/external/`: `credits --check`, which CI runs, fails if any
  source outside the labs, the tools and the tests names it, or names a reference model.
- The reference models (restricted licences) are fetched only on request, are never
  committed, and never go into the engine or a game.
- Captures of them are ours and may be shown.

**The scene:**
- **The row:** each model on a plinth, scaled to fit a metre, its meshes placed as its file
  places them.
- **`--model NAME`:** one model alone, the camera framing its bounds, for a capture beside its
  Khronos screenshot.
- **Sponza** shows only alone, at its own size, the camera at a person's height under its
  arcade.
- **Skinned models** (Fox, CesiumMan) stand in their rest pose: the lab bends their vertices
  by their skin's matrices at rest (`forge-anim`). glTF keeps a skinned mesh in its bind pose,
  and CesiumMan's is turned on its back.
- **Missing models** are skipped, logged, and named in the log line. The batch captures the
  scene only where they are there, so CI and a fresh clone capture nothing of it.

![The row, and each test model alone](images/physics-lab-models.png)

**The first set:**
- **The test models:** TextureCoordinateTest, TextureTransformTest, TextureSettingsTest,
  NormalTangentTest, NormalTangentMirrorTest and MetalRoughSpheres.
- **The objects:** WaterBottle and FlightHelmet.
- **The animated figures:** Fox and CesiumMan.
- **Sponza,** reference only: 262 000 triangles and 69 JPEG textures.
- **Size:** the ten open models are 619 000 triangles and 38 images. Their textures take
  534 MiB of video memory as RGBA8 with mips: FlightHelmet's fifteen 2048² maps are most of
  it. That is the case for block compression (D-047's table).

**What they found:**
- **Highlight NaN at roughness 1.** A material at roughness 1, glTF's default, gave a highlight
  exponent of 0. The shader's `pow(0, 0)` then produced NaN where the surface turns from the
  light, and bloom and TAA spread it into black squares (MetalRoughSpheres' roughest column,
  CesiumMan). The exponent now stays at least 0.001, in `RenderLayer::specular_power` and in
  the UV row.
- **`KHR_texture_transform`'s rotation had the wrong sign.** TextureTransformTest's arrows
  pointed at its red crosses. They now point at its green checks, as in Khronos's screenshot.
- **Double-sided materials and alpha cut-outs, drawn since #171.**
  - TextureSettingsTest's double-sided row now shows its check, and Sponza's foliage and
    chains are cut out.
  - **Raster:** a cluster with a cut-out or double-sided row takes a second hardware pipeline.
    It culls no face, and its fragments are tested: a single-sided row's back faces and a
    cut-out row's texels under its `alphaCutoff` are discarded. The other clusters keep a
    fragment shader without `discard`, and with it the early depth test. Since #265 the cull
    lists the cut-out clusters apart, in the same order, and each pipeline runs over its own
    list: before, both ran over every visible cluster, each skipping the other's.
  - **Rays:** the shadow, probe and reflection rays test the same texels, as an any-hit
    shader would. A double-sided row has no inside for the probes.
  - **Our own models:** Blender exports every material double-sided, and our models are
    closed. `assets/blender/*.py` now export them one-sided, and the five `.glb` files' flags
    were set so; their geometry is unchanged.
- **Sponza (#171).**
  - **Dark at the lab's fixed exposure** (EV 15, sunny 16). The arcades are lit by light that
    bounced several times off sandstone with an albedo near 0.2, about 8 stops under the open
    ground. Metered from the scene (`--time-of-day 0.5`, EV 11.8), they read as in a
    photograph.
  - **Its traced copy is the drawn model.** Cut to the default 40 000 triangles, Sponza's
    262 000 stood up to 0.7 m off. That left a dark band over a vault, and the probes saw gaps
    in its walls. A room (`ROOMS`) is now cut to 300 000 triangles for the rays: all of it.
  - **A glow along the curtains' hems:** probes under the lab's floor, lit by the void's sky,
    leaked into everything within 4 m above it. The drawn floor is now 20 m deep, out of
    their reach; its physics is unchanged.
  - **The start:** the first ~50 frames were too bright, then dimmed over 200, 8 times
    brighter at the first frame. See the probes' start in `docs/ARCHITECTURE.md`; the mean
    brightness now holds within 1.5 % from the tenth frame.
  - **Shimmer:** indoors, at the high exposure, the probes' 128 rays shimmered: 7.5 % of a
    still view's pixels changed over TAA's 16-frame cycle. A room gets 256 rays (2.6 %, TAA's
    own share on its fine textures).
  - **Too dark in the shade** (#175; the owner: "everything goes dark" looking at a curtain):
    the probes were 4 m apart, the city's spacing, in a courtyard a few metres wide. Those
    around the curtains stood in the columns or deep in the arcades.
    - **Measured** at a fixed exposure (`--fixed-exposure --show-gi`): the curtain's shaded part
      got about 12 lux of bounced light, against about 2 200 from the open sky alone. Its
      sunlit part read 840 cd/m², the shaded part 0.19: 12 stops apart.
    - **What followed:** the meter brightened the view to show the shade (EV 8.1 at the first
      curtain view), the sunlit cloth went past white, and only the dark half of the sun's
      soft edge stayed visible, which made it look hard and unsteady.
    - **The fix:** a room's probes are 1 m apart (`ROOM_PROBE_SPACING`, `--probe-spacing`);
      the same number of probes. The first curtain view meters EV 9.9; 16 % of a still view's
      pixels change over TAA's cycle, against 28 %; 0.17 ms more at 1600 × 900. The owner:
      "luminosity seems more consistent with the available light at every time of the day."
    - **Development options** found on the way: `--exposure-compensation`, `--meter-band LOW,HIGH`
      and `--fixed-exposure` (`--ev100` under `--time-of-day`).
  - **A blue fog at sunrise** (`--time-of-day 0`): the atmosphere's haze. Its volume lights
    the air by the open sky and the sun, even under the arcade, and the exposure metered on the
    shade showed 30 m of it as fog. The haze now starts 100 m from the camera, as Unreal's sky
    atmosphere does by default. It also took a blue cast off the noon view.
  - **Left as they are:**
    - Thin streaks of sun on the floor through the gaps beside the curtains are sunlight.
    - The dark iron braziers' bright rims are the sky they reflect at grazing angles.
    - The glow round the courtyard's opening at sunrise is bloom (B).
  - **The sun's shadow edges on the curtains** were hard and shimmered (#172). The shape was
    right: a ledge across the courtyard over the curtains' folds. The penumbra was not.
    - **Why:** one ray per pixel and frame, to one of eight points on the sun's disc, left to
      TAA. Under an exposure 8 stops below the sun, one point in eight is already white.
    - **The fix (D-049):** NVIDIA's SIGMA denoises the shadow when NRD is installed
      (`tools/fetch-nrd.sh`), with the sun's disc widened to 1° for the shadows
      (`--sun-size DEG`). F6 or `--no-shadow-denoiser` turns it off, and
      `--shadow-reference` traces 256 rays a pixel to compare with.
    - **Measured** at frames 600–615, the per-pixel range over TAA's cycle on the curtains'
      penumbra: 5.0 codes before, 1.5 with SIGMA, 1.2 for the reference.
    - **Still shimmering in motion** (the owner, 2026-10-04): walking forward or along the
      path, the curtains' edge still shimmered with SIGMA. Most of it was the dark shade
      (#175, above): with a room's probes 1 m apart, moving forward, 7 700 pixels a frame
      change differently from the 256-ray reference, against 12 200.
    - **Without NRD**, AMD's FidelityFX denoiser (#173, `--shadow-denoiser ffx`, F6): still,
      the per-pixel range 1.8 (99th percentile 20) against SIGMA's 1.4 (9); moving, 10 800
      pixels a frame. Its filters reach about 8 pixels, short of the 1° sun's widest penumbrae:
      blocky steps along the curtains' edge, and some shimmer in motion. Better than no
      denoiser, which leaves the edge hard.

![Sponza: at the lab's fixed exposure with the probes and without, and metered at noon](images/physics-lab-models-sponza.png)

## `smoke`: the particles' first effects (issue #271, D-064)

```
cargo run --release -p physics-lab -- --lab smoke
```

![The smoke yard at 15 s: three chimneys and a fire smoking, a step's dust](images/lab-smoke.png)

*Frame 900 of `--lab smoke --fixed-step`: three chimneys of stacked blocks smoking and a fire's
smoke in a ring of rocks, drawn from the baked six-way flipbook (lit lobes, shaded undersides),
and two puffs of dust from the walker's last steps, at the lower right. The fire's embers are
there too, a few pixels each and lost in the daylight.*

Step 1 of D-064, grown from the splashes (#107).
- **Emitters as data:** the effects are records of `crates/forge-render/data/particles.toml`.
  Each gives a rate, lives, radii and colours at birth and at death, a launch cone and speeds,
  gravity or buoyancy, a drag towards the air, the wind's share and a curl-noise swirl, and how
  the particles are drawn: lit smoke or added glow.
  - A scene places streams (`Emitter`: chimneys, the fire) and bursts (`Burst`: a footstep's dust)
    through `Running::particles`.
  - The first three effects are chimney smoke, footstep dust and embers.
- **Deterministic streams:** a stream's `k`-th particle is born at `start + (k + ½) / rate`, with
  random numbers from its emitter's seed and `k`.
  - A unit test runs the same two seconds in frames of 1/60 s and of 1/7 s and gets the same
    particles, once each.
  - Two runs at once are identical to the pixel: at frame 360 on both paths, and at frame 900 on
    the mesh path. So are the occlusion A/B and mesh against fallback.
- **Simulation:** `particles/emit` and `particles/advance` run on the async compute queue.
  - Forces are integrated in steps of at most 1/30 s: gravity or buoyancy, then the drag as a
    relaxation towards the air, which is the wind plus a divergence-free swirl (the curl of three
    sums of sines).
  - Each particle is lit once a frame (D-064's point 4): one ray towards the sun against the
    scene's structure, and the light from above and below: the GI probes' at its centre where they
    reach (a puff takes the bounce off the floor and the walls round it), the open sky's beyond.
    In the smoke yard the white floor's bounce brightens the plumes' undersides (12 % of the
    pixels, up to 20 codes).
- **Drawing:** `particles/draw` draws soft puffs facing the camera, after the sky's compose and
  the splashes.
  - **The chimneys' and the fire's smoke** is drawn from a flipbook our own solver bakes (D-064's
    point 6, `forge_render::smoke_bake`).
    - **The puff:** simulated on a 64³ grid with Stam's stable fluids. It is fed as a cauliflower
      of seven spinning balls and grown by its heat's expansion, a divergence source in the
      pressure solve. Vorticity confinement keeps its curls.
    - **The frames:** 32 over its life, each ray-marched lit from the six axis directions (the
      light's transmittance a running sum along the grid's lines), packed in Unity's six-way
      layout in two 576² atlases.
    - **The draw:** a particle cross-fades the two frames about its age, turned by its spin and
      mirrored for half of them. It weights the six lights by the sun's direction in the
      flipbook's frame and darkens the sky's light in the core.
    - **The cost:** the bake takes about 2 s once and is then read from the derived cache, in
      1 ms.
  - **The other effects' puffs** (dust) are procedural:
    - turned by their own angle, three octaves of noise eroding them from the edge and churning
      over their life;
    - shaded as lumpy balls against the sun's way on the screen, with a wrap.
  - A puff is faded where it meets the scene, and hazed by the aerial perspective.
  - Smoke and glow share one premultiplied blend: a particle with no opacity adds its light.
  - The draw writes TAA's reactive mask over the splashes' (premultiplied too, under 0.9).
  - Its shaders compile without fused multiply-adds (#277).

**Numbers** (1600 × 900, RTX 5070 Ti, frame 360, best of three): 492 particles alive at most,
none dropped.
- `particles/draw`: 0.085 ms with the flipbook's larger puffs and their four reads (0.022 ms
  with the procedural puffs).
- `particles/advance`: 0.005 ms.
- `particles/emit`: 0.001 ms.

The frame was 1.65 ms.

**Sparks that meet the scene** (D-064's point 2, the TLAS part; and point 3's streaks):

![A grinder's sparks at midnight, streaking onto the floor and bouncing off it and a chimney's foot](images/lab-sparks.png)

*Frame 360 of `--lab smoke --fixed-step --time-of-day 1.5`, the right chimney's foot.*

A grinder before the right chimney throws 45 sparks a second down onto the floor. They bounce
off it and off the chimney's foot.
- **Meeting the scene:** an effect with a `bounce` sends a ray along each step against the
  static structure. Where the ray hits, the particle stops 1 cm short. The part of its velocity
  into the surface comes back times the bounce (0.35 for the sparks), and the part along it
  is slowed by 30 %.
  - **The normal:** the ray query gives none, so two more rays 2 cm beside the first find the
    surface's plane, only on a hit.
  - The movers are not met yet.
- **Streaks:** an effect with `streak` is drawn from where it was 1/50 s ago to where it is, a
  pixel wide at least, its light spread along it.
- **Visibility:** by day they barely show, as real sparks in the sun.
- **Cost:** `particles/advance` 0.005 → 0.018 ms with 832 particles alive at most; the frame
  1.65 → 1.72 ms.

**The fire's flames** (D-064's point 6, `smoke_bake::bake_fire`):

![The fire at midnight: flames in the ring of rocks under their smoke, embers rising](images/lab-fire.png)

*Frame 360 of `--lab smoke --fixed-step --time-of-day 1.5`, the fire.*

- **The bake:** the smoke's puff again, its heat drawn as a flame's glow.
  - Each texel marches towards the camera, adding the glow of the heat it crosses (deep red,
    orange, then yellow-white, brighter with the heat's fourth power) through a soot thinner
    than the smoke's.
  - 32 frames in one atlas, the light stored as its square root. It bakes once with the smoke
    and is read from the derived cache after.
- **The draw:** the `fire` effect (16 a second, rising) is a glow drawn from it. A particle
  cross-fades its frames by age, turned and mirrored as the smoke's are, and adds the effect's
  colour times the flame's light.
- **Visibility:** at night the flames burn orange with a white-hot base. By day they are lost
  under the smoke.
- **Cost:** `particles/draw` stays at 0.085 ms (927 particles at most), the frame at 1.72 ms.

**The fire's light** (D-065's penumbra filter, #270, `smoke::lamps`):

![The fire at midnight lighting the yard: the rocks' soft shadows on the floor](images/lab-fire-light.png)

*Frame 360 of `--lab smoke --fixed-step --time-of-day 1.5`: the fire lights the floor, the
chimneys and the plumes' undersides, and its ring of rocks casts soft shadows outwards.*

![The rocks' shadows before and after the filter](images/lab-fire-penumbrae.png)

*The rocks' shadows under TAA, frame 360: each pixel's own rays (`--no-lamp-filter`, left) and
the filter (right).*

- **The lamp:** in the flames, 0.8 m over the floor and as large as they are (12 cm), at 1 900 K
  and about 150 cd. It rises and falls by up to an eighth a few times a second, from the scene's
  clock, so `--sea-time` holds it still. By day it barely shows.
- **Its shadows:** a 12 cm light 0.8 m up gives the rocks penumbrae about half a metre wide on the
  floor. With each pixel's own rays they came out dithered in streaks, and the lamp waited for
  D-065's denoiser. The filter keeps them smooth.
- **A still camera, frames 10 apart** (the clock held, `--sea-time 6`), the pixels that change by
  more than 2 codes:
  - under DLAA, 1.44 % before and 0.034 % with the filter;
  - under TAA, 10.9 % and 3.9 %, against 0.73 % without the fire's light. Hard shadows
    (every ray to the fire's middle) leave 0.56 %, so TAA's remainder is the soft shadows'
    change from frame to frame.
- **Cost:** +0.08 ms in the zones, the frame 2.04 → 2.12 ms (`docs/PROFILE.md`).

**Left for the next steps of D-064:**
- the depth buffer's collisions (smoke, dust) and the movers;
- sorting alpha-blended effects, with the smoke re-tuned. A sort far to near was tried: under it
  the fire's oldest, largest puffs covered the young detailed ones in a dark blur (D-064);
- a dust flipbook (the frames blended by motion vectors were tried and left out: with 32 frames
  a frame's content moves about a texel to the next, and the warp changed 37 pixels, D-064);
- the dust volume;
- the village's chimneys at dusk and the walker's steps (#266).

DLSS's own mask was tried and left out: this Streamline's DLSS reads none of the hints the
reactive mask was tagged as, and the output stayed bit-identical (D-064).

## `lamps`: the sharpness room at night, lit by lamps (issue #270, D-065)

```
cargo run --release -p physics-lab -- --lab lamps --time-of-day 1.5
```

![The sharpness room at midnight lit by three warm lamps](images/lab-lamps.png)

*Frame 60 of `--lab lamps --fixed-step --time-of-day 1.5`: the room of `room` at midnight, open to
the night sky, lit by three lamps.*
- *A hanging bulb in the middle: 2700 K, 100 cd.*
- *A lamp in the back left corner, its hot spot where the walls meet: 3000 K, 60 cd.*
- *A dim one by the board, which lights its right edge: 2200 K, 25 cd.*

*The bulbs themselves are not drawn here (the village's lamps have globes). The lamps' colours are
balanced for 3 200 K, as a camera set for tungsten light sees them: warm, not orange.*

Steps 1 and 3 of D-065 (`forge_render::lamps`, `lamps_at` and `hit_lamps` in `meshlet.slang`).
- **The lamps:** a scene gives its lamps each frame through `Running::lamps`: small spheres in
  candelas and kelvin, in the world frame. The 64 nearest whose light reaches the camera are kept,
  a lamp reaching where its light falls to 0.05 lux.
- **The shading:** a pixel takes the three lamps with the most light there, and one of the
  others picked by its light (here there are only three).
  - The light is its candelas over the distance squared, by the cosine.
  - The lamps give highlights as the sun does. Every class takes them where it takes the sun's
    light.
- **The shadows** (D-065's penumbra filter, 2026-10-18), before the resolve:
  - "shadow/lamp rays" traces those lamps' shadow rays (two for the strongest) to a table of 128
    stratified points of their spheres, 16 a frame spread over every 4 × 4 pixels, all 128 over
    TAA's 8 frames. Neighbouring 4 × 4 blocks take different runs of 16 in each frame (since
    2026-11-07). It writes the share of their light that reaches the pixel.
  - "shadow/lamp filter" averages that share over a 7 × 7 tent of the pixel's neighbours on its
    surface, and "shadow/lamp spread" over 5 × 5 taps 4 pixels apart (2026-11-07, D-065): the
    room's frame changed by at most 14 codes on 0.07 % of its pixels, at a shadow's edge.
  - The resolve lights with every lamp unshadowed, times that share.
  - `--no-lamp-filter` keeps the rays in the resolve, to the sun's eight Vogel points a frame, as
    before.
- **The bounce:** each probe ray's hit takes one lamp, picked by its light, with a shadow ray. The
  walls send the lamps' light back, and a face turned away from every lamp is no longer black.

**Checks:**
- **Determinism:** two runs at once are identical, and the mesh path matches the fallback.
- **Shimmer, a still camera's frames 10 apart:**
  - under TAA, 0.05 to 0.10 % of the pixels differ by more than 2 codes (0.21 % with step 1's
    independent sphere points);
  - under DLAA, 0.0003 to 0.011 % (the room unlit: 0.0102 %).
  - With the penumbra filter, frames 200 to 280: 0.081 % under TAA (0.078 % before) and
    0.0040 % under DLAA (0.0041 % before). The room's bulbs are small, its penumbrae narrow.
- **Cost:** three lamps over the whole view, four rays a pixel, take `shading/standard` from 0.16
  to 0.64 ms with the strongest lamp's second ray (the frame 0.84 → 1.74 ms). With the penumbra
  filter, best of three: "shadow/lamp rays" 0.30 ms, "shadow/lamp filter" 0.15 ms and
  `shading/standard` 0.66 → 0.39 ms, the frame 1.84 → 2.02 ms.

## `bistro`: an authored scene to measure against (D-083 step 1)

```
cargo run --release -p physics-lab -- --lab bistro
cargo run --release -p physics-lab -- --lab bistro --time-of-day 1.5
cargo run --release -p physics-lab -- --lab bistro --view=-23.700,6.855,-0.704,-93.13,-15.93 --fov 36.22 --fixed-exposure --ev100 11.74
```

The Amazon Lumberyard Bistro's exterior (ORCA, CC BY 4.0, `CREDITS.md`): 1,296 meshes,
2.83 M triangles, 134 materials. It is the first of D-083's authored scenes, for measuring
Forge's image, load and frame against, first against NVIDIA's renders, then against a
path-traced reference (step 2). The third line is NVIDIA's Exterior_1 view at the exposure its
picture fits. The Bistro is metered, by day half a stop brighter than the shared meter (D-089);
`--fixed-exposure --ev100 E` holds one exposure for a comparison.

**Getting it.** It is never in the repository.
1. Fetch the archive by hand into `assets/external/bistro/` (git-ignored).
2. Convert it once: `blender -b --factory-startup --python tools/fbx-to-gltf.py -- IN.fbx
   OUT.gltf`, which writes `converted/`:
   - the meshes and nodes as glTF, without images or lights;
   - each material's DDS maps by role (`BistroExterior.textures.json`);
   - the FBX's 2,401-frame camera path (`BistroExterior.camera.json`), whose first frame is the
     scene's start.
3. NVIDIA's three exterior renders sit beside it, in `reference/`.

**The maps** (`forge_render::dds`, `TextureSet::add_compressed`, `external_layer`):
- **As stored:** read as their blocks with their mips, never decoded. BC1, BC3, BC5 and BC7
  formats are read.
- **Base colour:** sRGB. Its alpha is the opacity, cut out at a half where the map has any.
- **"Specular":** roughness in green, metalness in blue. Its red, which the archive's readme
  calls occlusion, is 0 throughout; read as occlusion, it blacked out every shadow, so it is
  left out. A map whose texels all hold one value (most are 16 × 16 of one) is read as its
  material's factors (`dds::uniform_color`): a row's own roughness decides its mirror rays,
  and the panes (roughness 0) had reflected nothing of the street under a map's factor of 1;
  they now show the lanterns and the street, as in Falcor's render.
- **Normal maps:** BC5, DirectX. Their green is turned over on the blocks at load. They are
  sampled through a view that reads their missing blue as one, (x, y, 1) normalised. A shader
  that rebuilt z moved every asteroid capture: the resolve near its code size limit (#355).
- **Emission:** sRGB, 2,870 cd/m² at full colour, as in the authors' renders: their renderer
  takes the emissive maps at a tenth of the photograph's scale, which Forge sets by its sun
  (D-084).
- **Factors:** each factor a map carries is 1. The exporter, which kept no images, had written
  its own defaults (roughness 0.553 everywhere).
- **Nothing else in the file:** the FBX holds no vertex colours, no emission strength, no
  glass transmission or index of refraction; its second UV set (lightmaps) is unused.
- **Sides:** Blender's import marks all 132 materials double-sided, which is not the authors'
  data. Both sides are drawn where the authors named a material so (".DoubleSided"), where it
  is cut out, on the awnings, banner and curtains, and where 30 % or more of a material's
  edges are open (`open_edges`): the lamps' chains, panes, signs, letters and petals, 31
  materials in all. Closed surfaces and the walls and kerbs (open where they meet, 10 to 26 %)
  keep one side. `bistro_open_sheets` (ignored) lists each material's share and rule.

**The sky** (D-084, `forge_render::environment`). By day the Bistro is lit as the authors lit
it: the archive's HDR photograph, `san_giuseppe_bridge_4k.hdr` (4096 × 2048, HDRI Haven).
- **Stored** as RGB9E5 with its mips, in Falcor's latitude-longitude layout.
- **Its sun taken out:** the texels over 40 times the map's mean round the brightest one,
  summed by solid angle, become the scene's sun (28.6° high, warm white) and leave the map. The
  FBX's sun (61°) lit the scene from the wrong side: NVIDIA's renders are path-traced under
  the map alone.
- **Its size:** the photograph's, 0.29° in radius (√2 times its texels' RMS angle, weighed by
  their light), close to the real 0.27°, in place of Forge's 1° for art (D-049); `--sun-size`
  overrides it. Under the 1° sun, the post's long shadow across the cobbles almost faded out
  where NVIDIA's is a crisp band; under the photograph's it is back.
- **The rest is the sky:** the sky-view table and its irradiance are read from the map, so the
  probes and the ambient see it; compose draws it behind the scene, without haze.
- **Its level:** the map scaled so that its sun has Forge's sun illuminance as Forge's atmosphere
  lets it through at its height (0.749 at 28.6°: 95,900 lux, a clear day's; D-084), its sky with
  it.
- **The hour:** `--day` and a daytime `--time-of-day` keep the photograph's sun. By night
  (`--time-of-day` from 1 to 2) the map is left out and the night stays Forge's.

**NVIDIA's Exterior_1** (`reference/`), the first picture matched:
- **The view:** fitted to six scene points and their pixels (`bistro_solve_view`, an ignored
  test): 4.5 px RMS, field of view 36.22°.
- **The numbers:** `--capture-linear PATH.hdr` writes the frame's scene light before the tone
  curve, cd/m² per channel (Radiance HDR, `forge_render::linear_capture`); a Falcor EXR's unit
  of radiance is 2,871 cd/m² (D-084), checked on the sky: 0.99 to 1.02.
- **The tone curve:** Falcor's tone mapper is Narkowicz's ACES fit, ×0.6, at a fixed exposure.
  Forge's AgX curves flatten the picture. At the same mean brightness, on a 160 × 90 grid, 15 %
  of Forge's default's cells (AgX punchy) are dark against the reference's 22 %, with a luma
  spread of 54 against 65; plain AgX 4 % and 48. ACES (Hill's fit) gives 20 % and 62, Khronos
  Neutral 21 % and 65. Most of the "darker shadows, warmer colours" was the curve. The Bistro's
  look takes ACES (the owner, 2026-10-29), as Falcor's ToneMapper applies it
  (`aces-narkowicz`); `--tonemap` and `r.tonemap` override it. Hill's ACES kept the lanterns a
  deep orange where Falcor's curve turns them a hot yellow-orange.
- **The exposure:** equal light gives Falcor's frame at EV 11.22: a unit of Falcor's radiance is
  2,871 cd/m², both curves take the 0.6, and Forge's exposure is 1 / (1.2 × 2^EV). Forge's frame
  matches Falcor's mean at EV 11.96 instead (mean luma 105.5 against 102.4, spread 60.9 against
  66.0, RMS 15.3): its scene is about 1.6 times too bright, measured with `--capture-linear` (the
  lit surfaces 1.2 to 1.3 times, the shade 1.5 to 5). Fixed exposure ignores
  `--exposure-compensation`, but for local exposure's middle grey when that is on.
- **The exposure since D-086 and D-088** (2026-10-30): NVIDIA's pictures fit EV 11.74
  (Exterior_1) and 9.34 (Exterior_2) on Forge's light, 11.26 and 9.06 on Falcor's: Exterior_1 at
  Falcor's default exposure, Exterior_2 2.2 stops brighter. The lab drew the Bistro at the shared
  fixed EV 14, 2.3 and 4.7 stops darker; the shared meter would draw it at 12.70 and 9.32. Since
  D-089 it is metered, by day with a stop and a half of compensation: 12.20 and 8.82, each about
  half a stop from its picture (mean luma 86 against 103, 76 against 65). A night start keeps the
  shared stop.
- **Close:** the light's direction, the sky, the overall level and contrast, the cobbles
  (median luma 182 against 191), the shadows under the photograph's sun, and the emissive
  lamps since their calibration.
- **The near lamp post** (`Streetlight_Metal`, 8.5 % reflectance, roughness 0.74) shone white:
  its sun highlight weighed 0.4 as every metal's did. Measured against Falcor's linear render
  (`falcor/`, the post's pixels over the sunlit cobbles), it took 4.1 times Falcor's light; the
  extra weight off, 0.0071 against Falcor's 0.0145 (EV 15). A metal's highlight now weighs its
  reflectance times its lobe's normalisation (D-085): 0.0147, olive grey as in Falcor.
- **The emissive surfaces** (their light alone: a render less the same without emission, in
  both renderers, Forge's Neutral capture inverted to Falcor's units): the glowing glass and
  bulbs at 0.83 of Falcor's luminance, the colours read alike (the maps' sRGB). The light they
  throw on the street is 0.09 of Falcor's: Forge's probes, 2 m apart, carry it, and their rays
  seldom meet a bulb. By day it is lost under the sky's (Falcor's own difference is mostly its
  noise); by night it is the whole light, the night picture's step: the emissive meshes as
  Forge's lamps (D-065).
- **Not yet:**
  - **The light round the near lamp post** looked about 1.4 times Falcor's (a white post there,
    0.127 against 0.092 at EV 15), measured before the Neutral curve's black offset was undone:
    to measure again. Its visible side faces a sunlit white front behind the camera.
  - **The cobbles' joints** are darker in NVIDIA's, and its shadows on the street a little
    deeper.

**Numbers** (1600 × 900, DLAA, RTX 5070 Ti, the path's first frame):
- **Load:** 10 s in all on the first run, the props cooked. The 405 maps, 925 MB of blocks,
  read in 0.5 s and uploaded in 1.1 s; the open edges measured in 0.47 s.
- **GPU memory:** 2.5 GB (textures 989 MB with the sky's 45 MB, geometry 628 MB).
- **Frame:** 3.2 ms of GPU by day under the photograph's sky and 4.0 ms at midnight.
  `gi/probe rays` takes 1.45–1.9 ms of it. The sky's passes take 0.03 ms. Exterior_1's view:
  3.74 ms, its panes' mirror rays 0.03 ms of it.

**The night's glowing pieces as lamps** (D-087; on when the run starts at night,
`--time-of-day` past 1; `FORGE_BISTRO_LAMPS=1` or `=0` either way; by day their light is lost
under the sun's and their 4 ms is not): each emissive section cut into its connected pieces (corners welded within a
millimetre): 160 pieces, 132 lamps. A bulb or a globe lights every way, a quarter of luminance ×
area candelas, a sphere of its area; a flat piece (a sign, a spotlight's glass) forward,
luminance × area along its normal (`Emission::flush`; a planar one, a panel or a quad of light,
by Lambert's cosine, its own rectangle, `Emission::Flat`, #369, #370); a street lantern, its glass
round its sides (seen from above 0, from below 0.32 of its side's area), luminance × its side's area
level, by the elevation's cosine and those shares by its sine (`Emission::Prism`, #372; a cone
before it, whole to 30° above the horizon, its side's light straight down). The colour is the emissive
map's mean over the piece, read at about a point a texel, as the lamp's tint. A lantern's inner
shell faces in and is left out: Falcor's emitters shine from their front alone. Their rows take
`RenderLayer::lamp`, so the probes' rays leave their glow out. 149,000 lm in all, made in 60 ms.
At the Night view (`--time-of-day 1.5 --ev100 2.22 --fixed-exposure`, linear, Forge over Falcor
on a 16 × 9 grid):
- **Light:** without them, 0.04–0.3 on the lit fronts and the street. With the 64 nearest (the
  default choice until #372; every lamp lighting every way), 0.7–1.3 in the middle, the street
  0.7–0.9, the far left street dark past the 64. With every lamp (132; `--all-lamps` then, the
  default since #372) and the lanterns' cone: the street 0.97–1.08, the upper fronts 1.0–1.4,
  the café's front 1.15–1.5. Since #372 the lanterns' glass shares (`Emission::Prism`): every
  lamp at 0.987 of Forge's path tracer with them (tiles' mean ratio), 22.1 ms.
- **Still:** a still camera's frames 10 apart differ on 4,230 pixels (0.29 %) with the 64,
  6,217 (0.43 %) with all, against 261,857 (18 %) before. The same without the probes or the
  mirror rays: the resolve's choice of the lamps it traces, and the thin geometry (0.37 % by
  day).
- **Cost:** 4.1 ms of GPU at midnight without them; 8.6 ms with the 64 nearest (lamp rays 2.2,
  lamp filter 1.1, the resolve +0.9); 11.2 ms with all (lamp rays 3.3). Each lamp has no
  region and reaches 27 to 70 m, so every pixel takes most of them. With the probes a metre apart
  (the look since Exterior_2), 13.6 ms with all: each probe ray's hit weighs every lamp.
- **Not Forge's to match:** the beam over the flower basket and the basket's leaves, 1.5 to 3.6
  times Falcor's: Falcor draws a material one-sided unless its name says `.DoubleSided` and
  shades a back face black; Forge draws the awnings' beams (an "Awning" sheet) and cut-out
  leaves from both sides. NVIDIA's own Night picture leaves the basket out of its frame.
- **Pictures:** with `--no-purkinje`. Forge's night vision (D-046) fades colours under 3 cd/m²
  and tints them blue, and the street at this exposure is about 1 cd/m²: the cobbles came out
  grey where Falcor's are warm. The linear captures come before it.
- **Not yet:** the string lights' colours glow less on the fronts; the cobbles are a little less
  red; the scooter's paint is less glossy.

**Exterior_2** (the terrace under the awnings, down the street to the gallery): its camera
solved from ten points (the two "ART GALERIE" signs, four wall lanterns, two post lanterns, two
of the café's globes), `--view=13.378,2.280,11.709,48.33,-0.50 --fov 38.90`, 2.6 px; NVIDIA's
picture is rolled 1.1°, which `--view` cannot give, so Forge and Falcor are compared unrolled
(`--ev100 11.22 --fixed-exposure`, Falcor 1,024 paths a pixel). Forge's light over Falcor's:
- **The shade under the awnings:** 1.2 to 1.5, as Exterior_1's, the probes 4 m apart carrying
  the street's light in; the undersides that face the dark terrace (the awnings' boxes, the
  cornice) 3 to 6, near black in Falcor.
- **The sunlit street and fronts:** 0.9 to 1.4.
- **A seam of sun down the café's pillar:** a line 2.8 px wide of full sun (1,860 cd/m² against
  4 beside it), where Falcor shows a hairline (26 over one pixel). Not the shadow rays' start,
  the rays' cut of the meshes, the level of detail, the mirror rays, the probes, the shadow
  denoiser or back faces: the same with each off or exact. The converted glTF opens a seam of
  about a centimetre between pieces of `Paris_Building_01` that Falcor's own reading of the FBX
  keeps closed; `tools/fbx-to-gltf.py` changes no geometry, so Blender's FBX import is the
  suspect. Not pivots or geometric offsets (two post-rotations in the FBX's 1,299 models); its
  n-gons' triangulation, which Blender and assimp do each their own way, next.
- **Back faces:** the awnings' beams and the flowers' leaves, black in Falcor, lit in Forge (as
  the night's).
- **The probes a metre apart** (the authored scenes' look until D-088's bounce: six cascades,
  41,472 probes, +0.65 ms): the awnings' undersides from 3–6 to 1.5–2, the terrace's floor and
  tables 0.6 to 1.2. Exterior_1's shade, 15 to 40 m off, is past the finest cascade and keeps
  its 1.3 to 2.7; 1 m over the whole view takes 8.6 ms and leaves 1.3 to 2.0. GTAO at 5 m darkens
  the open ground as much as the shade (0.3 to 0.6). Since 2026-10-30 the authored scenes' probes
  are 2 m apart, the traced bounce lighting what the camera sees: as near Forge's path, for
  0.56 ms less (D-088). With the bounce off (`r.gi.trace 0`, or without NRD) they stay 2 m apart,
  not measured against Falcor.
- **The reflection in the café's right window** (the owner, 2026-10-30: "the window inside the
  reflection ... is different than the nvidia one"):
  - **Its detail:** a mirror ray's hit took each map's average (its last level, as the probes'
    rays do), so the house across the street showed flat: no curtains behind its grilles, no
    stones in its pilaster. The hit now reads its maps at its UV, at the level of the pixel's
    cone there (`ray_hit_seen`); its albedo shows the curtains, the stones, the bricks. Lit, the
    room behind the curtains' lace is as bright as the lace (the hit's probes, as the shade's
    above), so the curtains still read weakly. A still camera: 5,244 pixels against 5,237 before,
    no shimmer added.
  - **Its place:** about 40 px to the left of Falcor's. The café's panes' corners lean 12.5° off
    their faces on average (27° at most) in the converted glTF; set to the faces' own, the
    reflection moves 17 px further left. Falcor's (assimp's reading of the FBX) lean more, and
    NVIDIA's picture is Falcor's: a converter matter (Blender's FBX import against assimp's), not
    the mirror rays'.

**Matte** (`FORGE_BISTRO_MATTE=1`, as the Falcor script's `BISTRO_MATTE`): the base colours and
normal maps kept, no "Specular" map, roughness 1, no metal: the diffuse light with the real
albedos (D-088).

**Diffuse** (`FORGE_BISTRO_MATTE=diffuse`, as the Falcor script's `BISTRO_MATTE` with
`BISTRO_DIFFUSE`): as matte, without any reflection (an index of refraction of 1 in Falcor).

**Clay** (`FORGE_BISTRO_CLAY=1`, as the Falcor script's `BISTRO_CLAY`): every material a 50 %
grey diffuse, its normal map kept, no glow: the light alone, compared with Falcor's switched to
Lambert at 16 bounces. The shade 1.3 to 1.8 at Exterior_1, the café's window bays 2 to 3 at
Exterior_2 (D-088).
- **Cut-outs kept** (2026-10-30): a cut-out row's map is turned one grey at load, its alpha kept
  (`dds::grey_keeping_alpha`), and brought to 0.5 by its factor. Without them the leaf cards and
  the flower baskets drew whole. Falcor's clay does draw them whole: it clears the base colour map
  and its alpha with it (`BISTRO_CLAY_CUTOUTS=1` keeps a cut-out's map, in its own colours); the
  Bistro's clay differs by 0.03 stops between the two.

**Every triangle traced** (2026-10-30): an authored scene's meshes go to the rays as drawn,
whatever their size, as Falcor traces them (elsewhere a mesh over 40,000 triangles is traced at a
coarser cut). The large tree (its trunk and both crowns in one mesh of 45,540 triangles) was cut
coarser than its trunk drawn: the rays from the drawn bark started inside the traced trunk, met
its back and found no light, and the trunk came out black in every mode, the path tracer's as
well. Seven meshes were over the budget; the frame costs the same (7.22 ms at Exterior_1, 7.18
before).

**The diffuse light's references and its traced bounce (D-088):**
- **`--set r.gi.reference=N`:** 32 rays a pixel, no denoiser, slow:
  - 4: a path without the probes, Forge's own reference. In clay it is within 1.0–1.15 of Falcor's
    at both views.
  - 2 and 3: one or two bounces traced, the probes after.
  - 1: the 2 m near field first proposed.
- **`r.gi.trace`, on by default:** the bounce as the frame traces it, one ray a pixel a frame,
  denoised by NRD's REBLUR, GTAO's contacts under it (`r.ao.contact`, 0.6 m). Its first version
  (half the pixels a frame, no GTAO, the probes a metre apart) took Exterior_1 against Falcor from
  1.0–1.75 to 0.86–1.12; as built, Exterior_1 in clay stands 0.029 from Forge's path (0.041
  then), for a frame of 6.88 ms (4.49 with the probes alone a metre apart). `--set r.gi.trace=0`
  gives the probes alone.
- **`r.gi.probe_ahead`, 20 by default:** the most metres the finest probe cascade stands ahead
  along the view, as far as the view reaches.
- **`r.gi.cache`, `auto` by default since 2026-10-31 (D-090), `off` in a scripted run
  (`FORGE_CFG=none` or `--no-cfg`):** a cache read where the bounce's rays meet a surface, in place of the
  probes:
  - `auto`: SHaRC (below) where the hit is indoors, the probes elsewhere. The lab's authored rooms
    (the Cornell box, the classroom, the bedroom, the kitchen) are indoors throughout; the Bistro
    and the chart outdoors, where SHaRC is not even created (the frame costs what `off` costs).
  - `port`: D-088's surface cache, Bevy Solari's world cache on kajiya's dense index. The frame
    costs the same.
  - `sharc`: NVIDIA's SHaRC, from the ignored `sharc-sdk/`, on a GPU with 64-bit atomics. The
    frame costs 0.05 to 1.3 ms more (`docs/PROFILE.md`). Two runs differ in a few levels, hence
    off.
  - In clay against Forge's path (frame 300, measured together on 2026-10-30), the probes, the
    port and SHaRC:
    - Exterior_1: 0.029, 0.043, 0.048.
    - Exterior_2: 0.150, 0.088, 0.101.
    - The village's landing: 0.762, 0.166, 0.089.
    - The village's room: 0.138, 0.060, 0.068.
  - Both caches read a few per cent darker than the path (D-088).

**Not yet:**
- **The lamps' cost:** 10.7 ms of GPU at the Night view with the nearest 64 (4.1 without),
  every lamp lighting every surface in reach (D-065's clustered lists still to come).
- **The seam down the café's pillar** (above): the converter's FBX import against assimp's.

## `chart`: the material test chart against Falcor (D-083 step 2)

```
blender -b --factory-startup --python tools/material-chart.py -- assets/external/chart
FORGE_CHART_SKY=sky-side-30.hdr cargo run --release -p physics-lab -- --lab chart --view=0,6,-4.5,180,-43 --fov 45 --capture-linear chart.hdr
```

One file both renderers read, so that Forge's surfaces are measured as a whole against Falcor's
path tracer, not one at a time as the Bistro's lamp post was (D-085).
- **The scene** (`tools/material-chart.py`, glTF, factors only): a 40 m ground of 18 % grey; four
  rows of seven spheres, 0.4 m, at roughness 0.05 to 1 (grey and red dielectrics, silver and gold
  metals); a row of tiles in front (white and 18 % diffuse, a smooth dielectric, a rough metal).
- **The skies:** a uniform sky of radiance 1 and a sun disc of 0.5° whose irradiance is 10, from
  the side or in front, at 60°, 30° and 10°; Falcor's layout, written as Radiance files by the
  script itself (Blender's writer cut the sun's 43,776 to 90.5). Forge takes the sun out of the
  map as the Bistro's (9.99 of 10) and scales the map to 128,000 lux: a unit of the sky is
  12,800 cd/m².
- **The comparison:** Forge's `--capture-linear` over 12,800 against Falcor's EXR
  (`chart.pyscene`, intensity 1), each sphere's and tile's mean.

**First measures** (sun from the side at 30°, Forge over Falcor; Falcor at its 3 bounces):
- **Diffuse:** the grey spheres from 0.90 (smooth) to 1.47 (roughness 1), the white tile 1.49,
  the 18 % tile and the ground 1.81. Falcor's diffuse is Frostbite's renormalised Disney model
  (1 / 1.51 at roughness 1), Forge's Lambert.
- **Metals:** smooth ones far too dark (silver 0.21, gold 0.28: the sun's glint, held under
  D-085's cap, is missing), rough ones far too bright (silver 5.7, gold 6.8: Forge's rough metal
  is a white diffuse; Falcor's single-scatter GGX loses most of the light, which a real rough
  metal does not). Gold comes out silver: Forge's metals do not tint their reflections.
- **Red:** like the grey, its highlight's white weaker when smooth (green 0.151 against 0.281).

## `classroom`: a room lit through its windows, against Falcor (D-083, D-088)

```
blender -b --factory-startup --python tools/pbrt-to-gltf.py -- PATH/classroom/scene-v4.pbrt assets/external/classroom
cargo run --release -p physics-lab -- --lab classroom --view=-1.6905,1.2716,5.8865,-8.705,1.622 --fov 35.9834 --capture-linear classroom.hdr
```

"Japanese Classroom" by NovaZeeke (CC BY 3.0) in Benedikt Bitterli's pbrt-v4 conversion, fetched
by hand outside the repository (`CREDITS.md`):
- **The converter** (`tools/pbrt-to-gltf.py`, Blender headless): the pbrt-v4 subset Bitterli's
  conversions use, to one glTF in world space (79 shapes, 103,832 triangles, 44 materials, 3
  maps), its camera (`classroom.view.txt`), and its sky in Falcor's layout: the infinite light's
  equal-area map turned into the world, the distant light drawn in as a 0.5° disc of irradiance
  10. Forge takes that sun back out (9.97 of 10); a unit of the sky is 12,800 cd/m², as the
  chart's. `classroom.pyscene` is Falcor's scene of the same files.
- **The comparison:** Forge's `--capture-linear` against Falcor's EXR times 12,800, the mean
  |log2| of 16 × 9 tiles. Falcor with Lambert's diffuse (`BSDFConfig.slangh`'s `DiffuseBrdf`),
  16 bounces, 4,096 samples a pixel: its default Frostbite diffuse is darker at roughness 1
  (1/1.51), a stop indoors over the bounces.

| Classroom | Forge's path | the probes | `r.gi.cache port` | `r.gi.cache sharc` |
|---|---|---|---|---|
| Clay | 0.090 (×0.98) | 0.353 (×1.14) | 0.154 (×0.92) | 0.156 (×0.92) |
| Clay, the sun alone | | | | 0.174 (×0.91) |
| Clay, the sky alone | | | | 0.142 (×0.96) |
| Textured | | | 0.151 (×0.98) | 0.149 (×0.98) |

The port's clay row measured 0.145 (×0.93) when it was built. 0.154 is measured again beside
SHaRC on 2026-10-30, after D-086's changes to the surfaces. With clay diffuse alone on both sides
(D-083's correction, 2026-10-31): Forge's path 0.098 from Falcor, the probes 0.434, the port
0.097, SHaRC 0.100; pbrt-v4 0.066 from Falcor, Forge's path 0.048 from pbrt.

- **The sun and the sky apart:** the classroom under its sun alone (the map's disc), the sky's
  share as the whole less the sun's, both renderers being linear in their light. With the sky
  alone Forge's path matched (0.067); with the sun alone the band under the ceiling was 0.5 to
  1 EV bright: the rays' hits started their sun rays 15 cm along `n + sun`, above the ceiling
  (D-088, "The hits' shadow rays start by their cut"). Before that fix the path was 0.184
  (×1.08), the probes 0.416, the cache 0.127 (×1.005).

**The probes' sky:** a stop bright (×1.35 with the sky alone): 2 m apart, the probes outside the
room's thin walls and over its ceiling light it (D-088, "The probes' sky leaks into the
classroom"); 1 m apart ×1.04, 0.5 m ×1.00. The cache matches the sky (×0.98).

**Not yet:** both caches a few per cent dark (×0.92 in clay, the sun's bounce ×0.91; SHaRC's
deficit is the first item of D-083's calibration); the probes'
leak, which waits for the owner's choice (the cache at the hits, or finer probes); thin bright
seams in the ceiling seen directly; the textured materials (the coated whiteboard, the metal
frames).

## `cornell`: Falcor's Cornell box, lit by its ceiling's light alone (D-083)

```
python tools/cornell-box.py assets/external/cornell-src
blender -b --factory-startup --python tools/pbrt-to-gltf.py -- assets/external/cornell-src/cornell.pbrt assets/external/cornell
cargo run --release -p physics-lab -- --lab cornell --view=0,2.8,12,0,0 --fov 37.8493 --time-of-day 1.5 --capture-linear cornell.hdr
```

The Cornell box as Falcor's test scene builds it (`media/test_scenes/cornell_box.pyscene`): its
sizes, colours and light written as a pbrt-v4 scene by `tools/cornell-box.py`, ten times its size
(a room 5.5 m wide: Forge's probes and ray offsets are set for metres; the light's radiance stays,
so the image is the same at every scale). Every surface Lambert's diffuse; the light a quad of
1.3 m facing down, emitting Falcor's 5 × (17, 12, 4).
- **Three renderers, one file:** pbrt-v4 renders the `.pbrt` itself; `tools/pbrt-to-gltf.py` turns
  it into Forge's glTF and Falcor's pyscene (`tools/falcor-render.sh cornell-lam16 ...`, its line
  in the script's header). Falcor's glTF import leaves the light's strength out
  (`KHR_materials_emissive_strength`): set by hand. Falcor's black sky is turned off
  (`BISTRO_LIGHTS=emissive`): sampling a black map is NaN in Falcor.
- **In Forge:** at night (`--time-of-day 1.5`), its sky map left out. An emitter of factors alone
  (no emissive map), outside the Bistro, glows in cd/m² and lights at night as a lamp (D-087): at
  30 cd/m² a unit of Falcor's light (a room lit at night: walls about 20 cd/m², the quad 1,900),
  the quad is one flat lamp of 9,900 lumens. Compared with Falcor's render times 30;
  `tools/gi-compare.sh`'s `cornell` view leaves out the black void's tiles (72 of 144).

**Measured (2026-10-31):** Forge's path (captured with the lamps off) 0.025 from Falcor
(×1.000); the probes 0.322 (×0.93), the port 0.255, SHaRC 0.261 (×0.96). pbrt-v4 (built from
`mmp/pbrt-v4` outside the repository, the CPU renderer, 1,024 samples a pixel in 5 minutes)
renders the `.pbrt` 0.055 from Falcor (×0.987): the three renderers agree.
- **On the way, two faults found** (D-083's first baseline):
  - At Falcor's daylight unit (12,800) the box's light overflowed the probes' half floats at
    night (0.17 lux the reference).
  - The bounce, the port and SHaRC counted a lamp's glow on top of its lamp: the floor at twice
    Falcor's.
- **A flat piece's lamp lay off its face** (#369, #370): it gave the back wall and the tall
  block's front half of Falcor's direct light (11.4 against 21.8 cd/m²). The quad is now
  `Emission::Flat` (D-087): Lambert's emitter, its own rectangle, its shadow rays ending at it,
  its unshadowed light exact (Lambert's formula for a polygon, clipped at the surface's
  horizon). The probes 0.207 from Falcor, the port 0.092, SHaRC 0.096 (with a disc in its plane
  and its light from its middle, 0.243, 0.125, 0.132; before, 0.322, 0.255, 0.261). Forge's path
  with the lamps on is 0.021 from itself with them off: the lamp holds.

## `bedroom` and `kitchen`: two rooms lit by their own lights at night (D-083)

```
blender -b --factory-startup --python tools/pbrt-to-gltf.py -- PATH/bedroom/scene-v4.pbrt assets/external/bedroom
cargo run --release -p physics-lab -- --lab bedroom --view=3.4556,1.2124,3.2990,49.187,-0.973 --fov 39.4305 --time-of-day 1.5 --capture-linear bedroom.hdr
```

"Bedroom" by SlykDrako (CC0) and "Country Kitchen" by Jay-Artist (CC BY 3.0), in Benedikt
Bitterli's pbrt-v4 conversions, fetched by hand outside the repository (`CREDITS.md`), converted
as the classroom (the kitchen with `kitchen` for `bedroom`, its view in `tools/gi-compare.sh`).
Lit at night by their area lights alone, as the Cornell box: each emitter a lamp (D-087), at
30 cd/m² a unit of Falcor's light.
- **The converter's emitters:** each emitter's colour is its light over the scene's brightest,
  that light its strength, so emitters of different lights stay different materials where an
  importer drops the strength (Falcor merges alike materials and reads no
  `KHR_materials_emissive_strength`; `tools/falcor-render.sh` sets it back with
  `BISTRO_EMITTER_STRENGTH`). Clay keeps the emitters, on both sides.

**Measured (2026-10-31):** Forge's path (lamps off) 0.098 from Falcor in the bedroom's clay,
0.110 in the kitchen's; textured 0.392 and 0.206 (the converter's materials, as the classroom's).
The probes, the port and SHaRC read about ×6 over Falcor in the bedroom and a stop over it in the
kitchen: both rooms' main lights are large panels behind fabric (the curtains, the blind), and a
flat piece's lamp was a disc of its area centred half its radius in front of it, past the fabric
(#370). The converter makes pbrt's `diffusetransmission` an opaque diffuse (Forge and Falcor
alike); pbrt renders the fabric translucent (the curtains 0.45, the blind 0.3 to 0.2). The GPU's
frame, one run each: 4.8 to 5.1 ms with the probes, 4.7 to 5.0 with the port, 5.1 to 5.4 with
SHaRC.

**With the panels' lamps their own rectangles** (`Emission::Flat`, D-087, #369, #370):

| From Falcor | the probes | the port | SHaRC | Forge's path |
|---|---|---|---|---|
| Kitchen, clay | 0.128 | 0.097 | 0.092 | 0.064 |
| Kitchen | 0.354 | 0.191 | 0.232 | 0.206 |
| Bedroom, clay | 0.849 (dark) | 0.274 (#371) | 0.237 | 0.114 |
| Bedroom | 1.191 (dark) | 0.596 (#371) | 0.445 | 0.392 |

The clay rows are diffuse alone on both sides, the rooms' emitters black (D-083's correction of
2026-10-31); pbrt-v4's kitchen in clay is 0.052 from Falcor's, Forge's path 0.044 from pbrt's.

Forge's path with the lamps on against itself with them off (the lamp model alone): the
kitchen's clay 0.073, the bedroom's 0.097. The lamps hold, so the rooms measure the techniques.
The bedroom's light comes out from behind its curtains after many bounces in a 27 cm gap: SHaRC
follows it (0.172 from Forge's path in clay, the same each run), the probes a metre apart do
not, and the port is unstable there (two runs 0.16 to 0.27 apart, #371). As a disc in the
panel's plane with its light from its middle (the step before), the bedroom was a stop dark even
in Forge's path: the disc missed the panel's top and bottom, and the recess beside its edge took
a third of its light.

## `openings`: what an opening lets into a house's probes (issue #446)

```
cargo run --release -p physics-lab -- --lab openings --time-of-day 0.75 --clouds 0 --capture-linear c.hdr
cargo run --release -p physics-lab -- --lab openings --time-of-day 0.75 --clouds 0 --set r.gi.reference=4 --capture-linear c-path.hdr
```

Three rooms of white matte walls (0.8) in a row, each 4 m square and 2.7 m high inside, under a
ceiling slab, on a concrete floor slab 0.15 m over the lab's ground; walls 0.3 m thick, as the
village's (`demos/physics-lab/src/lab/openings.rs`). Room A (west) has an open window in its
south wall, 1.2 m wide and 1.4 m high from a sill 0.9 m up, with no glass: the probes and the
path pass clear glass alike, so an open hole tells the same. Room B is lit only through a
doorway from A, mid-wall; room C only through a doorway from B, by the north wall, so it sees
none of A. Each room is a region with its own grid (D-068, D-078), the window's reveals and the
doorways laid out as the village lays out a house's. The camera starts in C's south-east corner
looking at its doorway; B's view is `--view=7.7,1.65,-0.6,71.6,-6`, A's
`--view=0.6,1.65,-3.4,-157.6,-5`.

**Measured** (2026-12-13, the laptop, 15:00 without clouds, linear at frame 200 of 240,
800 × 450, the whole frame's mean, cd/m²):

| Room | the probes | the path (`r.gi.reference 4`) | ratio |
|---|---|---|---|
| A, facing its window | 1042 | 1083 | 0.96 |
| B, one doorway from A | 61.4 | 53.5 | 1.15 |
| C, two doorways from A | 2.86 | 1.72 | 1.67 |

The probes' excess grows with each room further from the opening, as on the village's landing
(#446: twice the path's light). **What it is not, measured in C:**
- **Not too few probes:** probes 0.5 m apart read 3.24, 0.25 m apart 3.38. The excess grows with
  them.
- **Not the grids' inset:** their outer probes 0.1 m from the walls rather than 0.35 m read 2.80.
- **Not the cascades:** with the room probes' hits taking the grids' light alone, C reads 2.30
  (1.34 times the path). That trial also took the window's outdoor light from A's probes, so
  part of that drop is A's.

## `FORGE_DYNAMIC_SCENE`: the scene edited as it runs (issues #220, #338)

The rain's scene built to take and free meshes and instances in place (`reserve_dynamic`), its
pages streamed:
- **The editor's checks** (`=visible`, the default under the ground):
  - an instance added at frame 30, moved at 45, removed at 60;
  - `=promote` and `=swing` promote it to a mover of a pool instead of moving it, and demote it
    where the move takes it (`docs/demos/city-plan.md`, "Promoted while they move").
- **`=cells`: streamed cells** (#338 step 4, D-077's streamer):
  - **The world:** a flat grid of 16 m cells (`forge_world::FlatGrid`, level 2 of 64 m roots).
    Each cell holds four props in the sky over the pyramid, placed by its id as a game's data
    would.
  - **The viewer:** crosses the view along x from 100 m west to 80 m east, frames 30 to 330.
  - **The streamer** (`forge_render::CellStreamer`): its worker makes D-037's plan (a reach of
    2.5 cells, a hysteresis of 0.25) and loads the nearest cells first, at most 8 cells an edit.
    Each frame takes every edit its position asks for (`update_settled`), so a run's frames do
    not hang on the worker's timing.
  - **Measured** (without proxies, `FORGE_CELL_PROXIES=0`): 26 cells in 4 edits at the start.
    Then, as the viewer moves, 2 to 4 cells load ahead and 2 unload behind, 33 to 37 cells in,
    the worker 0.3 to 1.2 ms an edit.
  - **The far cells' proxies** (D-077, 2026-10-22, on by default): past the 2.5 cells and to 6, a
    cell shows its proxy, its four props merged into one mesh of rocks (`forge_geom::proxy`),
    cooked on the worker and added as one instance (`GridCells::load_proxy`). 123 cells come in
    at the start (26 as their props, 97 as proxies) in 16 edits, 133 ms of the worker. As the
    viewer moves, 1 to 4 cells swap each way an edit, taken out and brought back in the same
    edit, 9 to 13 ms of the worker with the cooking. Two runs give the same frames (0 pixels
    every 60 frames), and a validated run is clean.
  - **The cells it faces first** (#345, the same day): the viewer faces east, its way
    (`CellStreamer::view_facing`), and past its own cell each cell's priority grows with its
    angle off that way, one straight behind counting as twice as far. The same cells come in
    (the frames are the same, 0 pixels), those ahead first: as a game takes them
    (`FORGE_CELL_REALTIME`, an edit a frame), the first edits bring the viewer's cell and those
    ahead of it, and a turn of more than about 15° orders the queued loads again.
  - **Determinism:** two runs give the same frames every 60 frames (0 pixels).
  - **At a town's scale** (`FORGE_CELL_PROPS`, the props a cell; room for 200 000 instances):
    each edit builds the editor's top-level structure over every instance anew, so its cost
    follows the scene's size. It stays on the worker, off the frames:

    | Props a cell | Instances in | An edit (2 to 4 cells), median | The first 26 cells |
    |---|---|---|---|
    | 4 | 140 | 0.7 ms | 2.4 ms |
    | 100 | 3 500 | 1.0 ms | 3.4 ms |
    | 1 000 | 35 000 | 2.5 ms | 21.5 ms |
    | 4 000 | 140 000 | 7.6 ms | 84.7 ms |

    The frames' side of an edit (`apply` and the cells' sets) takes 0.01 to 0.03 ms at either
    scale. `FORGE_CELL_REALTIME` takes the edits as a game would, one a frame at most and
    unwaited: 50 edits over 400 frames, 37 cells in at the end.
  - **Past the scene's room** (#404, 2026-11-21): at 8,000 props a cell the cells in ask for
    more than the 200,000 instances. A cell that runs out part way gives back what it had added
    (`SceneEditor::give_back`) and stays empty until it leaves: 32 cells fail over the 400 frames
    (`FORGE_CELL_PROXIES=0`), the first after 7,503 of its instances, all of them taken out by
    the edit that would have brought them. Before, they stayed in the scene with no cell to take
    them out. A validated run is clean.

## Impacts by material (Phase 7)

When the app plays sound (an interactive run, or `--sound-record FILE.wav`), every scene's bodies
sound as they meet. Phase 7's contact events reach the material layer (D-007):
- **The contacts:** Jolt reports those begun in each tick (`World::contacts`: the two bodies, the
  point, the closing speed along the normal), sorted after the step, the same list every run. The
  lab keeps them only in a run of its own or a replay: a networked client's corrections step ticks
  again, which would sound twice.
- **What each body is:** its prop's row in the table the scenes are drawn with
  (`CityMaterials::sound`), the materials scene's patches their rows (`traction::ROWS`), the fixed
  world the floor's. Crates, decks, logs and dominoes are wood; barrels, beams and the wrecking ball
  metal; blocks, rocks, bricks and the floor stone; the balls rubber, which rings of nothing, so a
  ball sounds as what it lands on, struck softly (a 4 ms contact, no click).
- **What each weighs:** `World::masses`, none for a fixed body.
- **The sound:** `forge_audio::Impact::between` (`docs/demos/audio.md`): both bodies ring, the
  softer setting how long the contact lasts and clicking in its own band.
- **The budget:** each sound takes 0.1 to 1 ms to make, on the audio engine's maker thread, which
  the next frame waits for, and `drop`'s pile coming down begins some 700 meetings a second. So
  the hardest waiting meeting is made each frame, the others wait up to 4 frames (67 ms, what
  sound takes over 23 m) and are let go after, a moving body sounds again only 10 ticks after it
  last did, and eight are mixed at most (a family of voices).

Over 600 frames at the fixed step (`--sound-record`, `FORGE_SOUND=0`; the counts the same every
run):

| Scene | The first impact | Made | Let go | The game thread on them (in the call before the maker) |
|---|---|---|---|---|
| `materials` | tick 39: a ball on the brick, 6.27 m/s (a 2 m fall: 6.26), only the brick ringing | 19 | 0 | 0.19 ms (4 ms) |
| `drop` | tick 34: two stone blocks, 330 kg reduced, 0.66 m/s | 643 | 1 469 | 2.8 ms (223 ms, 0.37 ms a frame) |

In the recording the ball's landing is a step from −27 to −16 dBFS over the ambience's bed, in the
frame the log names.

**The player's steps** take the row of the body under its feet too (`Running::footing`): in
`materials` the walker's boots sound as brick (stone) for its first 160 frames, then wood, sand
(as grass) and snow (as gravel) for 120 frames each, then the ice (as stone) it slides to a stop
on. The marks by material (decals where a body struck) are proposed in D-079 (🟡, the owner's word).

## Captures

The batch (`tools/captures.sh`, set `lab`) takes `lab-drop90` (the rain in mid-air), its A/B
twin with the occlusion off (`lab-drop90-noocc`, 0 px apart: the movers are culled like
everything else), `lab-drop600` (the pile at rest) and `lab-net300` (the client's view through
`--net 100 --throw-every 45`: thrown balls in flight, the bot's corrections behind it), on both
geometry paths; and from the sea (#138) `lab-sea300` (what floats and the rocks on the floor) with
its occlusion-off twin, and `lab-sea-steer600` (the boat under way with the rudder over); and from
the playground (#139) `lab-walk150` (halfway up the stairs) with its twin, and
`lab-walk-crates240` (through the light crates); from the track (#140) `lab-drive300` with its
twin and `lab-drive-turn600`; from the field (#141) `lab-fly1200` (climbing away) with its
twin; from the break scene (#142) `lab-break85` (the ball through the wall) with its twin and
`lab-break300` (the wall broken, the column in pieces); and from the creatures (#143)
`lab-creatures120` (posed) with its twin, `lab-creatures-throw240` (struck by balls) and
`lab-creatures-limp240` (let go), and close on a mannequin's left arm (#169)
`lab-creatures-dq60` (its forearm twisted, by dual quaternions) and
`lab-creatures-corrective60` (its elbow bent, with the correctives), and close on the slimes
`lab-creatures-slime8-60` (on eight points a vertex); from the flood (#144) `lab-flood150` (the water running
down the basin) with its twin, `lab-flood300` (spread round the blocks) and `lab-flood150-columns`
(the columns drawn without the GPU's layer, #162); and from the
dominoes (#146) `lab-dominoes900` (a turn down) with its twin and `lab-dominoes3000` (all down);
and from the bridge (#147) `lab-bridge360` (the deck falling with two cars) with its twin and
`lab-bridge600` (in the gap); and the rocket (#148) at full throttle with the stick a tenth
pushed, `lab-rocket120` (climbing off the pad) with its twin and `lab-rocket600` (pitched over
downrange); and the tug-of-war (#149) through `--net 100`, `lab-tug-net200` (the sled on its way
right) with its twin and `lab-tug-net600` (over the line); and the spaceship (#150) at full throttle,
`lab-space90` (closing on the crates) and `lab-space150` (through them) with its twin;
and the glass tank (#156), the gate lifted at tick 31, `lab-tank90` (the wave climbing the far
wall) with its twin and `lab-tank-bench300` (the bench, the water settling), `lab-tank-hole120`
(the jet, the far wall white for a moment) and `lab-tank-blocks56` (the wave wrapping the cube);
and the sharpness room (#159), `lab-room60` (still) and
`lab-room-pan60` (slid sideways at 2 m/s into the same view); and the materials' patches (#203),
`lab-materials60` (the crates sliding off the snow's and the ice's ramps, the balls bouncing)
with its twin and `lab-materials800` (the walker at rest where it slid on the ice); and the
smoke yard (#271), `lab-smoke360` (the plumes risen, a step's dust) with its twin and
`lab-smoke900`; and the lamp room at midnight (#270), `lab-lamps60` with its twin.
