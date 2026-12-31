# Forge — How work flows

GitHub is the system of record: every piece of work is an issue; every Claude Code session
handles one issue. The owner steers through issues, labels and reviews; the sessions are
autonomous inside an issue.

**Current mode (2026-09-24): local `main`.** No branches or pull requests yet: sessions
commit on `main` locally and push when a step is working (a demo shows it, verification
passes). Reviews happen on the owner's machine and in the session's report. The
branch-and-PR flow below is the target and switches on when the owner says so.

## Repository settings (issue #16)

The repository is public; only collaborators can write. Settings that live outside git are
kept as files and applied by the owner with `tools/github-settings.sh` (an admin `gh`
login, safe to re-run):

- **Rulesets on `main`** (`.github/rulesets/`). *Keep history*, no bypass: no deletion, no
  force-push, linear history. *Pull request and green CI*: changes arrive by pull request
  with both CI jobs green and review threads resolved; the admin role bypasses it, which
  is how local-mode pushes to `main` keep working.
- **Secret scanning with push protection**: a pushed credential is refused.
- **Dependabot**: alerts and security-fix pull requests for crates; monthly grouped
  updates of the pinned CI actions (`.github/dependabot.yml`). Its pull requests are ours:
  a session merges them after CI when the owner says so.
- **The weekly dependency check** (the owner, 2026-10-28): `tools/deps-check.sh` writes the
  installed toolchain and SDKs against their latest releases, the crate updates `cargo update`
  would take (a dry run), how far the git pins and vendored crates are behind (ash's master,
  `third_party/gpu-allocator`) and the open Dependabot alerts to `captures/deps/latest.txt`; a
  scheduled session runs it on Wednesdays at 22:00 and posts what it recommends taking on the tracking
  issue. Updates are then ordinary changes, gated and night-checked, on the owner's word.
  - **Take the latest** (the owner, 2026-10-28): every library at its newest version, breaking
    releases included, even when it brings nothing for us. The bumps that change nothing go in
    one batch with one global test (the day check, the map check when the world's generation
    could move); an update that changes our output (meshopt's clusters) gets its own step with a
    before/after.
- **CodeQL** default setup (Rust and the workflows) on pushes, pull requests and weekly.
- **Private vulnerability reporting** (`SECURITY.md`).
- **Workflows from forks** wait for approval unless the author is a collaborator; CI runs
  with a read-only token and actions pinned to commit hashes.

## Issues

- **Types** (labels): `task` (engineering work with a definition of done), `feature`
  (owner-facing capability, may spawn tasks), `bug`, `research` (a research file or a
  decision), `decision` (needs the owner's yes).
- **Systems** (labels): `geometry`, `lighting`, `world`, `physics`, `netcode`, `audio`,
  `animation`, `materials`, `memory`, `task-system`, `tools`, `demo`, `docs`, `process`.
- **Milestones** are the roadmap phases (`Phase 1 — Render core`, …); the showcase demo
  work is tagged `demo` and lives in the phase it belongs to.
- An issue is ready when it states the goal, the definition of done (what must be true,
  which numbers, which docs) and the decision(s) it depends on. Sessions refuse issues that
  build on an untaken decision and ask for it instead.

## A session's life (target flow; in local mode steps 1 and 5–6 collapse to "commit on
## `main`, push when working, report")

1. Pick the issue (assigned or the top ready one of the milestone). Start a session in a
   worktree: `claude --worktree task-<n>` (or the desktop app's worktree option). The
   branch is `task/<n>-<slug>`.
2. Read `CLAUDE.md`, the issue, and the docs it points to. Plan in the issue if the plan is
   not obvious (a comment), then build.
3. Verify in the tier the change needs (below): `tools/verify.sh` picks it and runs it. Add
   the profiler numbers for anything touching performance.
4. Update the docs the change affects (research, decisions, demo pages, `PROFILE.md`,
   README options and keys).
5. Open the PR with the template, `Closes #<n>`, numbers and captures where relevant.
6. Answer review comments in the same session (`claude --resume task-<n>`), then stop. The
   session does not merge.

## Checking a change in tiers (issue #134, D-043)

A change is checked in the tier its paths need, not with the whole batch every time. The
owner approved this on 2026-10-02. `tools/verify.sh` reads the paths changed since the last
accepted commit (committed, staged, unstaged and untracked), picks the tier, says why, and
runs it:

| Tier | When | What runs |
|---|---|---|
| docs | Everything not yet pushed (the commits since `origin/main`, the working tree) is words: Markdown, `docs/`, `reports/` (`[docs]` in `tools/impact.toml`) | The credits check alone. Push, and post the issue's summary at once: CI skips the push |
| gate | Every changed path maps to no capture: `tools/credits/`, `.gitignore`, the headless crates | fmt, clippy `-D warnings`, the tests, the credits check |
| 0 | Every changed path is mapped in `tools/impact.toml` | The gate, the sentinels and the sets the paths select, on the mesh path. `--recook` when `forge-procgen` or `forge-geom` changed. With GPU code or shaders (`forge-render`, `shaders/`), also the fallback and the validation of those sets |
| 0, the day check (D-071) | A path is not mapped: `forge-gpu`, `forge-app`, the render graph, a shared pass or shader, `Cargo.lock`, the toolchain, the scripts | The gate and the sentinels on both paths, with their validation: a few minutes. The sets the mapped paths select, and the rest of the batch, run that night |
| 1 | The night check (`tools/night.sh`), `--tier 1`, or no accepted set yet | The full batch on both paths, validation, and the timings with `--timings BASE_BIN` |
| 2 | A milestone: every ~5 commits (the night check runs it when due), before a showcase, when a system closes (`--tier 2`) | Tier 1, the batch again with `FORGE_ASYNC=0` (it must match), `tools/origins.sh`, and the real-time tour for the owner to watch |

**The docs tier** (D-043 amended; the owner, 2026-12-13): a push of words alone runs no build.
- **Why:** nothing in the gate reads Markdown, `docs/` or `reports/`. No crate includes a
  Markdown file (`include_str!`, `#[doc]`), fmt and Clippy read Rust, the Luau check reads Luau,
  and the scripts kept with the reports are never run. Only the credits check reads a doc,
  `docs/credits-crates.md`, so it runs. On 2026-12-13, D-119's push (07c71b41) ran the full cold
  gate on the laptop: 7.5 minutes of build, then the tests and Clippy, for a Markdown edit.
- **What it looks at:** what a push would bring, the commits since `origin/main` as last
  fetched and the working tree (`--committed`: the commits only). It doesn't use the accepted
  set: CI has seen what is pushed, and a machine without accepted sets (the laptop) gets the tier
  too. A stale `origin/main` only adds paths, so fetch before the check to get the tier.
- **Forcing it:** `--tier gate` still runs the whole gate on words. `--tier docs` on other
  paths runs the credits check alone and says so.
- **CI skips such a push** (`paths-ignore` in `.github/workflows/ci.yml`, on `push` only):
  - **Pull requests keep every run:** the ruleset requires both jobs, and a workflow its paths
    skip would leave them waiting.
  - **The cost:** `main`'s CI status is the last code push's. A docs commit at the tip shows no
    run, and `gh run list` lists code pushes only. A red `main` can then come only from a code
    push. A toolchain release that breaks Clippy shows on the next code push, not on whichever
    push comes first.
  - **The saving:** in the 100 pushes before 2026-12-13, 26 were words alone. Each took 14 to
    23 minutes of both runners, 481 minutes of runs in all.

**The night check** (D-071, the owner's choice of 2026-10-18): the full batch moved out of
the day. Under DLAA (D-070) a Tier 1 takes about 25 minutes, and every push of a shared
change used to wait for one.
- **By day,** a shared change gets the day check above, a few minutes.
  - On 2026-10-18 it had grown to 24 minutes: a demo's changed source added its sets on both
    paths. Those sets now wait for the night (the owner asked for fewer needless checks).
  - A change whose images the session has already compared itself (targeted captures against
    the accepted set) is pushed after `tools/verify.sh --tier gate`. The night checks the rest.
    - **Capture just those images:** `FORGE_SETS=... FORGE_ONLY='ast240* lab-tank*'
      tools/captures.sh DIR`, then `tools/compare.sh` against the accepted set.
    - **When they changed on purpose,** accept them for the night with
      `tools/verify.sh --accept DIR COMMIT`. Otherwise the night fails on them.
- **At night,** a Windows scheduled task, "Forge night check", starts `tools/night.sh` at
  01:30 (00:30 until 2026-10-18; the owner moved it). It also runs when the machine wakes up after missing that time. It:
  - checks out `origin/main` in a worktree of its own (`../forge-night`), whose ignored SDK and
    asset folders are junctions to this checkout's;
  - runs Tier 1 there, or Tier 2 when a milestone is due, against `captures/accepted/`;
  - does nothing when the head already has a full set.
- **The result:** `captures/night/latest.txt` holds the verdict, the commit, the tier, and the
  failing lines when there are any. Each night's logs stay in `captures/night/<time>/`.
- **In the morning,** the first session reads `latest.txt`. A failed night is fixed before new
  work:
  - find the commit with `tools/verify.sh --base`;
  - fix it, or, when the images moved on purpose, run `tools/verify.sh --tier 1 --expect ...`
    and name the images in the report.
- `tools/night.sh --dry-run` makes or updates the worktree, says which tier would run, and stops.

**The first map's check** (D-062, #266; 2026-10-16): `tools/map-check.sh` shoots the village
on its own plan at 600 m (`city-plan --village 600`), one seed, from the air and from the views
the demo's log names (the first house's street, the green, the main road, the busiest
junction, the longest garden wall along a lane, the first storeyed house's hall, its open front door from the back of the hall (#275) and a room off it inside, and its first upper floor's landing looking back down the flight) and three walked paths, along the first house's street, through the first storeyed house's open door into its hall and over the longest low garden wall on a street (shot at the vault's top, #316), 240 frames each at a fixed step,
and compares each with `captures/map/accepted` by LDR-ꟻLIP; `--accept` makes the run the
accepted set. About two minutes: the check per commit for the map, where the tiers run at
milestones on the owner's word. The runs stay in `captures/map/<time>/` with a contact sheet.
Since 2026-12-13 a fixed-step run waits for its page reads each frame (D-018's amendment, #439),
so a view repeats to the pixel run after run; the walk can still come out one of two images 63
pixels apart (#439).
Since 2026-12-23 a view that parts from the accepted one by a hair (a mean under 0.005,
`FORGE_MAP_AGAIN`) is shot a second time: on the laptop a run in a few parts by a level on
scattered pixels under DLAA, and the first runs after a shader file changes nearly always do, for
an old shader put back as for a new one (#437, #459). Equal the second time, it was the run: the
check says so, keeps the first shot as `NAME.odd.png` and counts the view as equal. Parted
twice, it is the change. A check read without that rule cost an hour on 2026-12-23: a fix that
drew the same frame to the bit showed two views off, right after its shader was saved.
`tools/map-check.sh --no-rays` (2026-12-25, #461) shoots the same views in the tier without rays
(`--set r.rays=0`, what a first launch picks on an 8 GB laptop, D-111) against a set of its own,
`captures/map/accepted-no-rays`, its still views at frame 560 once the rooms' cubes have settled.
About five minutes. Run it after a change to what that tier draws with and the frame with rays
does not: the rooms' cubes and their openings, the shadow rings, the heights' light, the glass
without probes. Until it existed two faults of that tier's look were found by hand (#459, #460).
`--night` (2026-12-27, #470), with `--no-rays` or alone, shoots the same views at 21:00, the lamps
on, against sets of their own (`captures/map/accepted-night`, `accepted-no-rays-night`). Run it
after a change to the lamps, the rooms' light or the windows: three faults of the tier without
rays showed by night alone (#466, #468, #469). A path tracer's night frame is speckled at the
frames a capture takes: read its regions by their median
(`reports/2026-12-27-lit-window-glow/med.py`), not their mean.

**The light check** (2026-10-25, the audit's step 2): `tools/light-check.sh` shoots the
village's named views (the house's street, the green, the hall, the door, the room, the
landing) at three times of day (noon, the afternoon, a low sun) as HDR captures, and compares
the mean log2 luminance of named patches in each (`tools/light-patches.txt`, fractions of the
frame; `imgdiff --mean-log-in`) with a reference set, in EV of the scene's light: a lighting
change is judged where it landed and by how much, patch by patch, rather than by a whole
frame's ꟻLIP. The reference is the same views with the probes twice as dense (the cascades
0.5 m apart, the room grids 0.75 m, 256 rays: D-078's measure), made with `--reference` at a
milestone and kept in `captures/light/reference/`; a patch within 0.15 EV of it passes
(`FORGE_LIGHT_TOLERANCE_EV`). Beside it, the still-camera measure per view: the pixels that
differ between frames 200 and 210 with the camera still, under 0.5 % (`FORGE_LIGHT_STILL_PCT`).
Without rays (`--set r.rays=0`) a room's light is read at frame 560 or later, not 200: its
cubes' later rounds start 240 frames apart and the light rises with them until then (the
village's hall, 261 cd/m² at frame 200 and 292 at 560; D-108, 2026-12-24).
Two captures taken at different frames hold the clouds: `--sea-time 9.35` on both (the clock
the clouds drift with, held where frame 560 has it). The clouds' shadow dims the sun, and
between the path's frame 200 and this tier's frame 560 it moved 5 to 10 % of a view's light at
15:00: a week of tables read the tier that much low (`reports/2026-12-31-clouds-held/`).
The run and its table (`light.txt`) stay in `captures/light/<time>/`. Not run by the tiers yet:
by hand after a lighting change, and with the map check once its patches are placed on what
the issues name (#353, #334, #356: a far wall seen from two distances is the handoff rule).

**The light against the references** (2026-10-30, D-083's calibration, D-088):
`tools/gi-compare.sh [OUT_DIR]` runs each diffuse light technique (`r.gi.cache` off, port,
sharc) over the Bistro (in clay and textured, by day and at night), the classroom, the material
chart and the village's landing, room and street.
- **The error:** each technique against Forge's path tracer, pbrt-v4's renders and Falcor's
  (outside the repository, `PBRT_OUT` and `FALCOR_OUT`), by the mean |log2| of 16 × 9 tiles of
  light.
- **The cost:** the GPU ms of alternating runs.
- **The output,** in `captures/gi-compare/`: a sheet per view and `summary.md`.
- **Falcor's references:** `tools/falcor-render.sh NAME VAR=VALUE...` renders one with
  `tools/falcor-render.py` in Falcor's Mogwai (outside the repository), with Lambert's diffuse set
  for the render and put back after it (D-086), under the GPU lock. Its header holds the Cornell
  box's line. The Cornell box itself: `tools/cornell-box.py` writes it as a pbrt-v4 file from
  Falcor's test scene's numbers, and `tools/pbrt-to-gltf.py` turns that into Forge's glTF and
  Falcor's pyscene, so pbrt-v4, Falcor and Forge render the same box.
- **pbrt-v4's references:** `tools/pbrt-render.sh NAME IN.pbrt --flat --opaque [--clay]` renders
  one on the CPU (`PBRT_SPP`, `PBRT_THREADS` all but four cores) into `PBRT_OUT`, the scene first
  rewritten by `tools/pbrt-variant.py` as the converter's glTF gives it to Forge and Falcor (the
  faces' own normals, no diffuse transmission; `--clay` every material a grey diffuse).
- **When:** a change of technique, or of what the bounce's rays read, reruns it. The tables in
  D-088 were made by the session scripts it replaces. About an hour for every view; `FORGE_VIEWS` and `FORGE_REUSE=1` (keep the
  path tracer's captures) shorten it.

- **The pass tests** (2026-10-25, the audit's step 4): GPU tests in `cargo test`, each a pass
  over synthetic inputs run through the render graph on a device with no window
  (`forge_gpu::Headless`), its output read back and judged in milliseconds. They run with
  `FORGE_GPU_TESTS=1` (the gate sets it; CI's machines have no GPU and skip them, passing), one
  device at a time, the validation layer on: a test fails on the layer's errors too, naming
  them. The first two: the motion pass under a known pan and zoom (`taa.rs`: the convention
  DLSS and FSR depend on, which images that repeat to the bit cannot prove) and the luminance
  histogram over a known image (`exposure.rs`). A new pass gets one before a capture:
  `Headless::for_test`, `upload_image`, `frame`, `readback_image`, `finish`. Run one by hand:

  ```
  FORGE_GPU_TESTS=1 cargo test --release -p forge-render -- motion_pass
  ```
- **The hazard check** (2026-10-25, the audit's §1.2): `tools/hazard-check.sh -n 8 -f 120 -- DEMO
  ARGS` runs one scripted view many times under each of the render graph's debugging
  variables (`FORGE_GRAPH_NO_ALIAS`, `FORGE_GRAPH_ZERO`, `FORGE_GRAPH_NO_ASYNC`, `FORGE_ASYNC=0`,
  `FORGE_SERIAL_BARRIERS=0`, `FORGE_FULL_BARRIERS_BEFORE`) and compares the per-frame image
  hashes (`FORGE_HASH_IMAGES=1`) across the runs: a pass that comes out one of two ways gives
  two distinct lines over the baseline's runs, and the variable under which every run agrees
  names the hazard's class (an aliased transient, a read of texels nothing wrote, a wait between
  queues, a pass's own barrier). For #207 and #349, before their blanket barriers come out.
  `FORGE_HAZARD_PRECISE=words` adds a row under `FORGE_FP_PRECISE=words`: when it alone
  agrees, no synchronisation is at fault and the driver rounds those passes two ways (#277).
- **Every demo started on both tiers** (`tools/warm.sh`, #348, #455): builds the demos (the
  seven take about three minutes after a change to the renderer), then starts each for twenty
  frames as a scripted run draws it and again with `FORGE_NO_RAY_QUERY=1`, under the GPU lock,
  and prints each start's load time, the shading pipelines made and the impostors baked.
  - **So the owner's start is warm.** After a change to a shader's compiled code or to the
    renderer, each demo's next start makes its pipelines again and bakes the far plants'
    impostors again. The driver's cache is one per program, so each demo pays: on the laptop
    34 to 62 s a demo after one evening's changes.
  - **When:** before a push that changes the renderer, the app, the demos' shared library or
    a shader's compiled code, once for a piece of work (`CLAUDE.md`; the owner, 2026-12-23).
  - **So a demo that no longer starts is seen.** Neither the gate nor CI starts a demo on the
    tier without rays. On 2026-12-23 `physics-lab`, `city-blocks` and the island had overflowed
    the main thread's stack at their first frame there since the day before (#455: a Windows
    program's main thread has 1 MiB, and the app's frames took most of it; the demos' build
    scripts now ask the linker for 8 MiB, as Linux gives). The frames were the demo's state,
    87 KB, moved by value at every change of stage: 435 KB reserved for one frame's work. It
    is boxed since (#457), and the three demos start on 1 MiB again. A function's reserve reads
    from the program's code: `dumpbin -disasm:nobytes`, the size in `eax` before each call of
    `__chkstk` (the awk line is on #457).
  - A demo whose assets are not on the machine fails with its reason (the planet's elevation
    map on the laptop).
- **The sentinels** are fourteen captures, one or more from every demo:
  - meshlets: `static60`, `orbit120`, `noocc120`;
  - the ballad without AA: `ast-notaa600`, `ast240`, `ast240-noocc`, and its HDR output
    `ast-hdr600`;
  - the resident city: `city60`, `city60-noocc`, and the gallery `gallery60`;
  - since D-071: the island's `shot-island`, the lab's `lab-materials60` and the planet's
    `planet-ground`;
  - since D-070's FSR: the city under FSR 3.1, `city60-fsr`.

  They catch a change that reaches further than its paths say. They are also the day check of a
  shared change. Their validation runs the first run of the ballad, meshlets, the city (also
  under FSR), the island and the lab.
- **The sets** (`FORGE_SETS` of `captures.sh`, `validate.sh` and `timings.sh`): `meshlets`,
  `ballad`, `city`, `island` (the city's island and the island demo's shots), `sentinels`,
  `all`. `FORGE_PATHS` picks `mesh`, `fb` or both. The images keep their names.
- **`tools/impact.toml`** maps path patterns to sets. The first pattern that matches a path
  wins. A path no pattern matches makes the change shared: it gets the day check, and the
  night's full batch, until someone maps the path. Its `[recook]` and `[gpu]` tables add
  `--recook`, and the fallback with validation.
- **`--recook`:** the props are cached in `cache/meshes/` by their parameters' text and
  `COOK_VERSION`, not by the code that makes them. After a change to that code,
  `FORGE_RECOOK=1` passes `--recook` to the first run of each scene that cooks (the city, the
  gallery, the island's 2 m and 8 m grounds). The island needs it no more (#208): its
  products (`cache/world/`) and its tiles are keyed by the code that makes them, so a
  change to `forge-procgen`, `forge-geom` or `forge-terrain` remakes what it touches.
- **The caches keep only what is used** (#208, #209): a product's entry made by other code
  goes when the new one is written, a shader entry keeps its newest SPIR-V, and a file in
  `cache/meshes/`, `cache/world/` or `cache/shaders/` that nothing used for a month is
  removed at the next start, with partial writes older than an hour. The island's products
  are also capped at 4 GiB, least recently used first.
- **One root, `cache/`** (#213, D-053): `cache/shaders/`, `cache/meshes/` and `cache/world/`,
  from `forge_core::derived::cache_dir`. Ignored by git, never shipped, all regenerable: removing
  `cache/` costs one cold start. A tree's first start after #213 moves its `shader-cache/`,
  `mesh-cache/` and `mesh-cache/derived/` there (a rename each). An old directory whose new
  one already exists is left in place, the log says so, and it can be removed by hand.
- **Packed** (#215, D-054): the world's products and the cooked meshes' pages are stored
  compressed (`forge_core::pack`: LZ4, lossless): the products take a quarter of their old size,
  the meshes under 60 %. A format change makes every entry again at the next start, as a code
  change does: about 95 s for the island.
- **Accepted sets** replace the "before" batch. A passing run becomes HEAD's accepted set,
  `captures/accepted/<sha>/`: the base set's images with the run's on top, and
  `manifest.txt` (the commit, the tier, the build, the driver, each image's SHA-256 and the
  commit it was captured at). The next run compares with the newest accepted set of HEAD's
  history. `FORGE_ACCEPTED` points elsewhere, for example to share sets between trees.
  - A set is accepted only when the working tree adds nothing but gate-only paths to HEAD.
    Otherwise commit, then run `tools/verify.sh --accept RUN`: it checks that the commit holds
    what the run built.
  - The first set of a tree comes from a Tier 1 run. A baseline captured by hand is accepted
    with `tools/verify.sh --accept DIR COMMIT`.
- **Images a change is meant to alter:** `--expect 'mesh-island* mesh-shot-*'`. Their lines
  read "expected" and do not fail. The report names them and gives their ꟻLIP numbers. The
  pairs within the run (the A/B harness, mesh against fallback) must still read `0 px`.
- **The flake (#71)** is recognised by its signature and prints `FLAKE #71` (below). The
  accepted set keeps the base's image.
- **Options:** `--tier gate|0|1|2` forces a tier. `--base COMMIT` checks the change since
  COMMIT, and `--committed` leaves the working tree out (to check a commit again).
  `--sets SETS` runs Tier 0 on the sentinels and the sets named, whatever the paths map to: a
  change to a shared file whose code only one demo runs (#199's island ground in
  `meshlet.slang`), which the full batch would check for 20 minutes. Say why in the report.
  `--no-accept` keeps the run without accepting it, and `--dry-run` only prints the tier.
- **One GPU, shared:** before any demo runs, the script takes the lock directory
  `%TEMP%/forge-gpu.lock` (`FORGE_GPU_LOCK`). It retries every 30 s while another job holds
  it, and removes it when done. Run demos by hand under the same lock. On a machine with two GPUs (a laptop), set `FORGE_GPU=nvidia` so every run takes the NVIDIA one; without it the demos take the best GPU Vulkan lists.
- **Order:** build, fmt, then clippy, the tests and the credits check in the background, beside
  the captures, compare and validation. The timings wait for the tests: never both at once.
- **What it prints:** the base, the changed paths by pattern, the tier and why, each step with
  the seconds so far, and the verdict. It ends with what it left for Tier 2, and says when
  Tier 2 is due (5 commits since the last accepted Tier 2 run). The run and its logs stay in
  `captures/verify/<time>-<sha>/`.

Measured on 2026-10-02 (RTX 5070 Ti):

| Change | Tier | Time |
|---|---|---|
| a docs-only change | gate | 16 s (55 s with clippy's first run in a tree) |
| a docs-only change, 2026-12-13 (laptop, RTX 5060) | docs | 3 s; 51 s in a fresh tree, the credits tool's first build (the gate's cold build alone took 7.5 min there) |
| #133 (`def84e5`) against its parent | 0: sentinels, island, city; recooked | 233 s in all: 23 captures with the island cooked again (218 s), the gate beside them |
| #133 by hand, before this tool | 0 | about 4 min of captures |
| `ec4e626` (#133 to #135 since the last accepted set), `--tier 2 --timings` | 2 | 1 592 s (26.5 min) in all |

The Tier 2 run's steps, which also give Tier 1's (about 11 min, 20 with the timings):
- **The full batch:** 58 images (54 runs on both paths, recooked) in 390 s, then the compare.
  The 34 pairs within the batch read 0 px.
- **The batch with `FORGE_ASYNC=0`:** 333 s. It matched the async batch except for
  `fb-ast-taa600`, which flaked (245 px, recognised).
- **`tools/origins.sh`:** 39 s. **Validation:** 38 runs in 242 s, clean.
- **The gate:** beside the captures, done before them.
- **The timings:** 565 s.

Before #134 a check was quoted at 15–20 minutes of captures, a "before" batch and an "after"
batch. Accepted sets remove the "before" batch.

### The AMD check (#28)

`tools/amd-check.sh` runs meshlets, asteroids and the physics lab's yard, smoke yard (the
particles' rays and flipbooks) and lamp room (the lamps' light lists) at midnight on the dev
machine's AMD iGPU (RDNA 2): each on the mesh path and the fallback, twice, then under sync
validation.
It prints whether the reruns are identical, whether the mesh path matches the fallback (both
0 pixels) and the validation messages. A second vendor's driver finds what NVIDIA's lets
through: #28's mesh-shader hang, #207's barriers. It is neither a tier nor a gate: run it now
and then, on a night that has a Tier 2, after the Tier 2, and report what it found. It stops
at the first lost device. Read that run's log before anything else runs on the iGPU, and never
loop runs that may lose it: repeated losses once disabled both GPUs.

## The verification batch (`tools/`, issue #74)

Tier 1 runs the whole batch; Tier 0 a part of it. It runs on the owner's machine: the demos
need the RTX 5070 Ti and open on the secondary monitor without taking focus. It writes under
`captures/`, which git ignores. `tools/verify.sh` runs these steps; this is what each does.

**The captures draw with DLAA (D-070, 2026-10-18).** DLSS is the reference image, so the batch,
the map check and the timings run as the owner sees the demos. Shots that pass `--no-taa` stay
unanti-aliased: the ballad's culling A/B and HDR shots. Meshlets and the island demo have no
temporal anti-aliasing. DLAA's images are equal run to run and mesh against fallback; eight
scenes of every demo were checked bit for bit before the switch. On the laptop a run in three
of the village's walk parts from the others by a level on scattered pixels (#437, "The probes'
rays and the glass's come out one of two ways" below). A new driver or DLSS DLL moves
every image:
- the batch records both (`driver:` and `dlss:` in `batch.txt` and in each accepted manifest);
- `tools/verify.sh` stops when the base's set was captured otherwise and asks for
  `tools/verify.sh --rebaseline`;
- that option, on a commit with an accepted set and nothing drawn changed since it, captures the
  full batch and accepts it without comparing.
With changes in hand, re-baseline the base in a worktree, then verify the change.

**The captures keep the probes under the bounce (D-090, 2026-10-31).** `r.gi.cache` is `auto` by
default (SHaRC where the bounce's hit is indoors), but SHaRC's voxels follow its insertion order,
so its images differ from run to run. A scripted run (no settings file: `FORGE_CFG=none`, which
every script sets) keeps `off`, the probes, unless it sets `r.gi.cache` itself;
`tools/gi-compare.sh` sets each technique and measures them by error.

1. **Build the whole workspace first:** `cargo build --release --workspace` (a plain
   `cargo build` builds the engine and its tools alone, the workspace's default members since
   2026-11-01). Rebuilding only the demo you changed leaves the other demos stale. A stale binary writes an older frame block, and every
   capture then "differs" for the wrong reason.
2. **The batch:** `tools/captures.sh OUT [BIN]`.
   - The whole batch writes 58 captures: meshlets, the ballad at fixed steps (and its HDR
     output, #94), city-blocks and its island, and the island demo's four golden shots (#96;
     skipped for a baseline without the `island` binary), each on the mesh path and on the
     fallback. The HDR runs write the preview and the PQ codes (`-pq.png`, 16 bits), which
     `compare.sh` compares to the code. `OUT/batch.txt` records the commit, the sets, the
     driver and the binaries' hashes.
   - To capture an older commit, build it in a tree of its own:
     `git worktree add --detach ../forge-base <commit>`, then `cargo build --release --workspace`
     in that tree, then `tools/captures.sh captures/base ../forge-base/target/release`.
   - Each tree must be built in place, because the shaders' root and `cache/` (#213, one root:
     `forge_core::derived::ROOT`) are compiled into the binaries from `CARGO_MANIFEST_DIR`.
   - Remove the tree afterwards with `git worktree remove ../forge-base`.
3. **Compare:**
   - `tools/compare.sh NEW` compares with the newest accepted set; `tools/compare.sh BASE NEW`
     with a batch of your own.
   - The script prints the pixels that differ per image, then checks the pairs within the new
     batch:
     - the A/B harness: occlusion off and cone culling off against on, and `--show-culled`
       against the plain frame, where red shows as a difference. It runs on the meshlets
       bench, the ballad, the resident city and the island. The island's runs pin
       `--sw-raster on`: the automatic switch follows how many dense triangles the culls let
       through, so occlusion off would move it (#101). They stream the island's pages, as it
       starts: the pages its first view's cut wants are loaded before the first frame, so the
       fixed view reads none after and its frames depend on no read's timing (#121). Its 8 m
       ground streamed that way must equal it resident;
     - the mesh path against the fallback.
   - Every line must read `0 px`, unless the change is meant to alter the image. In that case,
     the report names the images, says why they changed, and gives their ꟻLIP numbers (see
     below).
4. **Validation:** `tools/validate.sh` runs every demo and path with the validation layer,
   synchronization validation included. A clean run prints only its header lines and the
   verdicts of the mip check ("mip check passed") and of the ACES 2.0 check ("tone check
   passed").
5. **Before pushing** (the gate, in every tier): `cargo fmt --all -- --check`,
   `cargo test --release`, `cargo run --release -q -p credits -- --check`,
   `bash tools/luau-check.sh` (the Luau game scripts against their definitions, D-072), and
   `cargo clippy --release --workspace --all-features --all-targets -- -D warnings` exactly as CI
   runs it (the demos linted too). A plain clippy run hides
   a lint that CI then fails on. The gate builds and tests the engine and its tools (the default
   members, as CI: the owner, 2026-11-01, "Just build the core engine and its modules, the rest
   can be built when needed"), with the demos the change touches; a tier with captures builds and
   tests every demo.
6. **Leave a trace a cloud session can read, when one needs it.** With `FORGE_KEEP_LOGS=1`
   every script keeps its runs' full logs under `OUT/logs/` and what it printed in
   `OUT/summary.txt` (`validate.sh` and `timings.sh` under `captures/validate` and
   `captures/timings`), and `compare.sh` its lines in `NEW/compare.txt`; without it (a local
   session) they print as before and keep nothing. `tools/report.sh NAME [DIR...]` gathers
   the kept files, the machine and the build (`env.txt`) and one contact sheet per directory
   into `reports/NAME/` (a few MB; the full-size captures stay out), to commit and push:
   `git add reports/NAME && git commit -m "Report NAME" && git push`. A cloud session reads
   the report from the branch; it cannot see `captures/`. What the scripts' output means:
   `captures.sh` prints a line per capture and says "NO CAPTURE" when a demo did not write
   one; `compare.sh` ends with "every line is 0 px: the pass" when nothing changed, which is
   the expected result of a change that must not move pixels; `validate.sh` prints each run's
   duration and log length, and a clean run shows no message under its header (the runs are
   short: a minute or two in all); `origins.sh` shows the same image at every offset since the
   cells record (issue #93), and showed the drift before it.

**Known flake (#71):** the ballad's TAA frame 600 (`fb-ast-taa600`, `mesh-ast-taa600`; since
D-070 the shot is `*-ast-aa600`, drawn with DLAA, and whether the flake stays is to be seen) can
differ from the same build by a few hundred pixels, each at most 22 levels off. How often
depends on the GPU's timing: on 2026-09-25 the mesh path's differed in nearly every run
(340–392 px), so a rerun proves nothing. Judge it by its signature instead: a few hundred
single pixels scattered on edges over the whole frame, ꟻLIP mean ≤ 0.0015 and largest
0.06–0.13 in seventeen flakes. A difference that does not look like that is real.
`compare.sh` judges it so (#134): a difference of `*-ast-aa600` against its base with at most
500 pixels, a ꟻLIP mean at most 0.0015 and a largest value at most 0.15 prints `FLAKE #71`
and does not fail. The largest value tells scattered pixels from a shape: a line of one pixel
20 levels off reaches 0.169 and a 3 × 3 block 0.261 (the table below). The HDR output's frame
600 (`*-ast-hdr600`, a sentinel) has TAA on too and flakes the same way: on 2026-10-02 two
runs in six, from both builds, by 238–299 px (ꟻLIP mean ≤ 0.0015, largest ≤ 0.082). Its PQ
codes then differ by 91 000–125 000 pixels in the dark (HDR-ꟻLIP mean 0.0034–0.0044, largest
0.16–0.19). So the preview is judged by the same signature, and the PQ codes are a flake only
when their preview flaked too, with an HDR-ꟻLIP mean at most 0.005 and largest below 0.22 (a
line of 20 codes reaches 0.24; on 2026-10-03 eight flakes reached 0.14–0.201, so the bound moved
from 0.2). One PQ code on at most 100 px of either HDR capture, its preview the same, is the
flake too (20 and 19 px in two Tier 2 runs that day). Since TAA's image is sharpened and its
history resampled through Lanczos-3 (D-045, 2026-10-03), the flake is larger: three runs of one
build were 1063–1121 px apart (ꟻLIP mean 0.0023–0.0024, largest 0.08–0.09), the PQ codes'
HDR-ꟻLIP mean 0.0063. So for the ballad's frame 600 the signature is now at most 1500 px and a
ꟻLIP mean at most 0.003 (the PQ codes: 0.008); the preview's largest value keeps its bound, which
tells a shape from scattered pixels. The PQ codes' largest then reached 0.284 (a few scattered
pixels on one rock's edge, the preview's own 0.078), so theirs is 0.30. The physics lab's dominoes at frame 3000 (`*-lab-dominoes3000`,
#146) flake too: on 2026-10-03 the fallback path's differed between a Tier 2 run's two batches by
3 px (3 levels, ꟻLIP mean 0.00001), and two more runs of the same build were 1–3 px from each
and from both, the physics' digest the same to the bit each time. `compare.sh` judges it by the
same signature, and it is left out of the mesh-against-fallback pairs, as the ballad's frame
600 is. Under DLAA (D-070) its frame 900 flakes the same way: on 2026-10-18 a day check's
fallback image with occlusion off was 2 px off (3 levels, ꟻLIP mean 0.0002), and three reruns of
that build gave 0, 0 and 4 px. `compare.sh` judges `*-lab-dominoes900`, its occlusion-off twin
and the pair of them by the same signature.

**The perceptual check (issue #75).** For each differing pair, `imgdiff` prints LDR-ꟻLIP:
the error a person would see when flipping between the two images, from 0 (none) to 1. It is
computed at 67 pixels per degree by default, a 4K monitor 0.7 m wide seen from 0.7 m
(`--ppd`), with `a` as the reference. It prints the mean (ꟻLIP's usual number), the weighted
quartiles of NVIDIA's tool, p50, p99, p99.9, the largest value and where it is, and how many
pixels reach 0.1, 0.2 and 0.5. `--flip-map map.png` writes the error map: black is no error,
pale yellow the largest. `compare.sh` puts the mean and the largest value on each line that
differs.

Which check applies where:
- **The A/B harness, mesh against fallback, refactors and speed-ups:** 0 px. ꟻLIP is only
  there to help read a failure.
- **Changes that may move pixels invisibly** (an order, TAA history, the flake, a baked
  table): the numbers go in the report. The threshold (D-017, accepted 2026-09-26 with a
  margin) is a mean below 0.02 and every pixel below 0.15: `imgdiff --max-flip 0.15
  --max-flip-mean 0.02` judges by it. A largest value above 0.15 sends the reviewer to the
  error map and the crops; isolated pixels (a silhouette or a shadow edge moved by less than
  a pixel, as in #93) pass, a speck, a line or a patch fails. The mean alone does not tell visible from invisible:
  the ACES 2.0 table's 1-level differences over a whole frame reach 0.012, GTAO's 0.011.
- **Look changes:** the mean, p99, largest value and error map go in the report, and the
  owner judges.

Measured on 2026-09-25 at 1600 × 900. The port matches NVIDIA's tool (v1.7) to six decimals
on every statistic, and its error maps are identical (0 px), at 30, 67 and 120 ppd:

| Pair | Pixels that differ | ꟻLIP mean | Largest | Pixels ≥ 0.1 |
|---|---|---|---|---|
| city, the new instance order (#38) | 399 | 0.0002 | 0.053 | 0 |
| city orbit, the same | 238 | 0.0006 | 0.045 | 0 |
| #71's flake, seventeen flakes (fallback and mesh) | 236–396 | 0.0010–0.0015 | 0.061–0.129 | 0–5 |
| ACES 2.0, the table against the per-pixel transform, six views (#76) | 0 above 2 levels | 0.003–0.012 | 0.034–0.046 | 0 |
| ballad, GTAO on the fill off against on (#55) | 34 663 | 0.011 | 0.824 | 19 025 |
| city, GTAO off against on (#48) | 171 102 | 0.026 | 0.496 | 37 730 |
| ballad golden image, AgX against ACES | 1 396 860 | 0.374 | 0.561 | 1 340 244 |
| on grey 128: one pixel 20 levels brighter | 1 | — | 0.079 | 0 |
| a line of one pixel, 20 levels brighter | 128 | — | 0.169 | 380 |
| a 3 × 3 block, 20 levels brighter | 9 | — | 0.261 | 21 |
| one white pixel | 1 | — | 0.379 | 13 |

It costs about 0.2 s per differing 1600 × 900 pair. Identical pairs skip it.

**HDR captures (issue #126).** Two 16-bit images are the HDR output's PQ codes (`-pq.png`,
#94). `imgdiff` counts their pixels at 16 bits (`compare.sh` passes `--tolerance 0`, so one
10-bit code counts) and prints the largest error in codes. Their ꟻLIP is HDR-ꟻLIP
(Andersson, Nilsson, Shirley and Akenine-Möller, Eurographics 2021):
- both images are decoded to light: Rec.2020 to Rec.709, 1.0 = 100 nits, colours outside
  Rec.709 clipped as an sRGB display would;
- both are tone-mapped (ACES) at one exposure per stop, from the one that puts the
  reference's brightest pixel at 0.85 to the one that puts its median there;
- LDR-ꟻLIP runs at each exposure, and each pixel keeps its largest error.

`--exr a.exr b.exr` writes that light, for NVIDIA's tool or an HDR image viewer. The port
matches NVIDIA's tool (v1.7) to six decimals on 28 pairs at 30, 67 and 120 ppd: every
statistic, the exposures included, and error maps identical to the pixel. It costs about
0.8 s per differing 1600 × 900 pair (nine exposures for the ballad).

HDR-ꟻLIP looks at the image over a range of exposures, the ballad's up to 7 stops above its
display, so it sees differences in the dark that the display hides. On a whole-frame change
its numbers run about five times LDR-ꟻLIP's on the SDR frame; on a speck they are about the
same. Measured on the ballad (`asteroids --tonemap aces2 --hdr offscreen`, 1600 × 900,
2026-10-02):

| Pair | Pixels that differ | Codes | HDR-ꟻLIP mean | Largest | Pixels ≥ 0.1 | In SDR (LDR-ꟻLIP mean, largest) |
|---|---|---|---|---|---|---|
| ACES 2.0's HDR table against its per-pixel transform, frames 240 and 600 | 719 762–755 552 | 2 | 0.021–0.025 | 0.090–0.102 | 0–2 | 0.0044, 0.034 (frame 600) |
| one code brighter over the whole frame | 1 440 000 | 1 | 0.037 | 0.070 | 0 | — |
| two codes, three codes | 1 440 000 | 2, 3 | 0.062, 0.083 | 0.115, 0.148 | 9 108, 246 153 | — |
| the field 100 km and 1 000 km from the origin (#93), frame 240 | 26 546–27 158 | 292 | 0.0019 | 0.577 | 510 | 0.0005, 0.266 |
| the same at frame 600, TAA on | 179 876 | 81 | 0.0061 | 0.523 | 127 | 0.0019, 0.072 |
| one pixel 20 codes brighter, then 60 | 1 | 20, 60 | — | 0.083, 0.192 | 0, 7 | — |
| a line of 128 pixels, 20 codes brighter | 128 | 20 | — | 0.240 | 390 | — |
| a 3 × 3 block, 20 codes brighter | 9 | 20 | — | 0.311 | 21 | — |
| GTAO off against on, frames 240 and 600 | 320 677–357 581 | 54–120 | 0.013–0.018 | 0.59–0.91 | 20 932–51 139 | 0.0034, 0.135 (frame 600) |
| a quarter stop brighter (`--exposure-compensation 0.25`) | 1 439 480 | 70 | 0.277 | 0.410 | 1 423 602 | 0.119, 0.201 |
| AgX against ACES 2.0 | 1 439 973 | 176 | 0.831 | 0.984 | 1 436 998 | — |

The largest values far from the origin are single pixels in the dark space, a dust mote that
moved, invisible on the display and glaring seven stops up. The synthetic pairs edit frame
600's PQ codes at its centre. Four more runs of frame 600 matched it to the code (#71's flake
did not show). The error maps of the GTAO pair, SDR above and HDR below, are in
`reports/2026-10-02-126/`.

What HDR differences are acceptable (D-017's second amendment, accepted 2026-10-02): the same classes
as LDR-ꟻLIP. For class 2 the largest value stays at 0.15, with the same rule for isolated
pixels: the 20-code line (0.24) and 3 × 3 block (0.31) fail, one pixel passes. The mean
becomes 0.05: the HDR table (0.021–0.025) and one code over the whole frame (0.037) pass, two
codes (0.062) fail. `imgdiff --max-flip 0.15 --max-flip-mean 0.05` judges by it.

**Performance:** `tools/timings.sh BASE_BIN [NEW_BIN] [ZONES]` times the usual views. It
covers the city (still, orbit, flight, every page resident), meshlets (still, orbit,
`--side 700`) and the ballad at 900p and 1440p. Each view runs three times per build,
alternating between the two builds. ZONES is a regex that also prints the matching GPU
zones, for example `cull`. `FORGE_SETS` times only some views (`city`, `island`, `meshlets`,
`ballad`; `sentinels` is the city, meshlets and the ballad at 900p). Put the numbers before
and after, or the F1 overlay's, in the report and in `docs/PROFILE.md`. The noise to beat:
the same build against itself (2026-10-02, all views, 565 s) stayed within 0.04 ms per view.
That is within 1 % except the island, at 1.400–1.439 ms (3 %).

The baseline's tree needs the SDKs the current one has: the demos load `nrd-sdk/bin` and
`streamline-sdk` from their own tree, and git ignores both. Without NRD the base draws the sun's
shadows without SIGMA (D-049), and the city then seemed 0.05–0.07 ms slower in the new build
(the Tier 2 of 2026-10-08, bisected to the trees, not to a commit). Copy them into the base's
tree; `timings.sh` warns when the two trees differ. On the owner's machine every tree's
`streamline-sdk` is a junction to one copy, `..\sdks\streamline-<version>` (2.14.16 since
2026-10-17): a new version goes there once, and the trees follow when the junctions are pointed
at it (`New-Item -ItemType Junction -Path <tree>\streamline-sdk -Target <copy>`).

**Far from the origin (issue #93):** `tools/origins.sh OUT [BIN] [ORIGINS]` captures the
city's south view and the ballad's frame 240 with the scene moved 10⁴, 10⁵, 10⁶ and 10⁷ m from
the world's origin along every axis (`--origin`, the camera and everything anchored to the
scene going with it), and compares each with the same view at the origin: pixels, ꟻLIP, the
difference and the error map beside each capture. A renderer without a precision limit would
give 0 px at every offset; the world-space `f32` instance table before #93 did not (the numbers
in `docs/research/large-worlds.md` §1). With the cells record (2026-09-26) an offset of whole
cells gives 0 px. The far offsets keep a residue that does not grow with the distance: the
offset's rounding inside a cell, turned into pixels by the traced shadows' edges and TAA. On
2026-10-02 (Tier 2 at `ec4e626`) it was 2 307–2 428 px in the city (ꟻLIP mean ≤ 0.0016, largest
0.093) and 1 518–1 519 px in the ballad (≤ 0.0005, 0.29), as in #98 (2 486–2 730 and 1 519).
TAA's sharpening (D-045) raised the city's to 4 013–4 193 px (≤ 0.0019, 0.106) on 2026-10-03,
and it stood there after #161 (4 020–4 191; the ballad 1 513–1 514). The clouded sky's light
(#163) took it to 4 467–4 747 px (≤ 0.0019, 0.101): brighter shade, the same residue. A change
of these numbers is what to look at. Run it for a change that touches how positions
reach the GPU, and in Tier 2, and put its lines in the report.

**Pops in motion (#363):** capture a steady approach, for example the village's walk-in from its
start view, `city-plan --village 600 --fixed-step --dolly 8 --frames 1800 --capture OUT/f.png
--capture-every 3`. Then run `pop-steps OUT --prefix f --region 192,0,1216,680 --from 66`
(`tools/pop-steps`). It lists the 16-pixel tiles whose brightness steps in one capture by more
than the steps before and after it: an LOD or a ladder switching in one frame (a tree's impostor
to its shells scored 5–12). Near objects sweeping past score too, so keep the region off the
screen's edges and the near ground. To name what popped, crop the frames around it, then run
again with the step turned off (`--impostors 0`) or shown (`--show-ladder`). For a reference at
full detail along the same path, `imgdiff a b --then a' b'` counts the pixels that change unlike
the reference, but at street level its noise floor is high. `tools/pop-check.sh` does the
walk-in at noon for 128 m and fails past 2 pops of 5 levels or more. It found 5 on the code
before 16c06454 and finds none since, in about a minute. The night check runs it after the batch
(its `pops:` line in `latest.txt`).

**Debugging aids:**
- `FORGE_TRACE_FRAMES=<file>` with `FORGE_HASH_IMAGES=1` writes per-frame hashes of the
  targets. The variable takes a path: `=1` writes a file named `1`.
- `FORGE_WAIT_IDLE=1`.
- Vulkan debug printf: `VK_LAYER_PRINTF_ENABLE=1 VK_LAYER_PRINTF_TO_STDOUT=1` with
  `--validate`.
- `FORGE_GRAPH_LOG=1` prints the render graph's plan: its batches, the queue of each and the
  timeline values it waits for, then each pass and its barriers.
- `FORGE_DEBUG_LABELS=1` labels each render-graph pass in the command buffers
  (`VK_EXT_debug_utils`) without the validation layer, for Radeon GPU Detective, RenderDoc and
  Nsight; `--validate` turns them on too.
- `FORGE_ASYNC=0` keeps everything on the graphics queue (no async compute, no transfer
  queue, `EXCLUSIVE` sharing): the serial reference to compare an async frame with (issue
  #77). Captures must match in both modes. On NVIDIA the serial frame puts a full barrier
  before every pass (#207: without, the yard's frame came out one of two ways from inputs that
  hashed alike), and since 2026-10-17 before every command in a pass too (the lab's dominoes
  still parted, the shading's output from inputs that hashed alike); `FORGE_SERIAL_BARRIERS=0`
  leaves them out, to study that, and the AMD iGPU's serial frame (`FORGE_GPU=amd`) still shows
  a missing barrier between passes. The dominoes' parting turned out to be fused multiply-adds
  (#277, below); whether #207's yard was too is yet to be tested without these barriers.
- `FORGE_FRAME_BARRIER=1` puts a full barrier at the start of each queue's first batch,
  which serialises frames on the GPU.
- `FORGE_GRAPH_NO_ASYNC=1` keeps every pass on the graphics queue while the device keeps its
  other queues (`CONCURRENT` sharing, the transfer queue, no serial barriers); a list of words
  (`=probe,sky`) keeps only the passes whose name contains one of them. It tells a race between
  the queues from one on the graphics queue.
- **A flake too rare to bisect: run two captures at once.** Two demos on the GPU together make
  timing races show far more often: the lab's dominoes, 1 in 3 Tier 2 batches, parted in half
  of the runs so (#277).
- The transients (#204):
  - `FORGE_GRAPH_NO_ALIAS=1` gives every transient its own memory. A list of words
    (`=taa,sun`) gives it only to the transients whose name contains one of them.
  - `FORGE_GRAPH_ZERO=1` clears every transient image to zero before its first pass
    (`=ao,taa` only those). A pass that reads texels nothing wrote this frame then changes
    the image. The clears are also barriers: a change can come from either.
  - `FORGE_GRAPH_RELAYOUT=N` creates the transients again on the graph's N-th frame with
    transients (a loading screen's frames have none). It does what a change of the frame's
    transients does: in the yard, the first spray at frame 116.
- `FORGE_PARANOID_BARRIERS=1` puts a full barrier before every dispatch, draw and blit; a list
  of pass-name prefixes (`=temporal/,debug/`) only before those passes. When it makes two runs
  agree, timing is involved; bisect with the prefixes. Run the control too (barriers only on
  the passes after the suspect): a barrier set can lower the odds by timing alone (#207).
- **A serial-only race's reference is serial with `FORGE_WAIT_IDLE=1`, not async (#207).** On
  the RTX 5070 Ti two hashed async runs of the yard differed, while wait-idle and full-barrier
  serial runs agreed on every hash of 1 200 frames. With `FORGE_HASH_IMAGES=1` the yard's serial
  runs part every time, so each step of a bisection takes one run.
- `FORGE_GPU=nvidia|amd|intel|<index>` picks the GPU (#67); the dev machine's AMD iGPU (RDNA 2)
  shows AMD's driver behaviour. NRD cannot load there (no push descriptors or pipeline
  robustness); the yard's frame repeats to the bit, serial and async (#207), and the mesh path
  matches the fallback to the pixel (#28). **Never loop runs that may lose its device:** one
  loss at a time, then look; repeated losses disabled both GPUs once.
- **`FORGE_CACHE_DIR` and `FORGE_SETTINGS_DIR`** (#289) move the derived caches (shaders'
  SPIR-V, meshes, world products) and the app's settings files out of the workspace. They are
  for a tool outside the repository that builds on the engine's crates by path. The shaders'
  sources and the assets are still read from the engine's tree. Unset, nothing changes.
- **A lost device on AMD: Radeon GPU Detective** (in the Radeon Developer Tool Suite). Start
  `RadeonDeveloperPanelCLI -m crash -p <process> --rgd-enhanced --rgd-text-summary
  --rgd-expand-markers -o X.rgd`, wait for "initialized successfully", run the demo with
  `FORGE_DEBUG_LABELS=1`, then `rgd --parse X.rgd -o X.txt --expand-markers`: the marker tree
  names the pass and the command in flight, and the page-fault summary tells a hang from a bad
  address. Do not start the developer service as well: it takes the panel's router. Wave
  analysis does not support RDNA 2. It found #28's hang: a mesh shader calling
  `SetMeshOutputCounts` in several branches (early returns) hangs RDNA 2; call it once, at the
  top level.
- **GPU-assisted validation** (`--validate` with `FORGE_GPU_AV=1`) instruments the shaders: it
  checks the bindless indices and device addresses the sync validation layer cannot see, and
  races on groupshared memory (it found NRD 4.17.3's, #210). Its buffer validation kills the
  demos on their first frame (`STATUS_FATAL_USER_CALLBACK_EXCEPTION`): run with
  `VK_KHRONOS_VALIDATION_GPUAV_BUFFERS_VALIDATION=false`, and
  `VK_KHRONOS_VALIDATION_DUPLICATE_MESSAGE_LIMIT=100000` to see past the tenth report. 1 200
  frames of the yard take two minutes.
- **Two runs that part (#161):** city-blocks' `FORGE_HASH_IMAGES=1` logs, each frame, hashes of
  the probes' irradiance atlas and the ambient occlusion (#207), the shadow rays' three images
  and the denoised shadow (#204), the lamps' shadows, the clouds, the scene colour (before and
  after the sky's compose, #277), the depth, the visibility, the probes' distances, the motion
  vectors, the scene colour as the anti-aliasing takes it (after the glass and the fog, #437),
  the motion vectors after the movers', the resolved image
  (DLAA's, FSR's or the frame as drawn; TAA's history until D-070) and the bloom's first level
  (#281) (`crates/forge-render/src/debug_hash.rs`). With `FORGE_HASH_PROBES=PATH` too, a hash
  per probe of the irradiance atlas is appended to PATH frame after frame (a probe's map is one
  8 × 8 tile; a frame is a word per probe slot, the cascades' rows then the rooms' pool): two
  runs' files give the first frame and the probes that part (#437,
  `reports/2026-12-23-capture-noise/probediff.py`). Until D-070 removed TAA, with
  `FORGE_HASH_SHARPEN=1` too, TAA's display pass drew a second time into a float image, hashed
  last: what the pass computes before the output's 8 bits round it (#281: it parted in 7 of 12
  pairs where the 8-bit image parted on one pixel in 5). Images that hash alike are alike: three images
  with one hash are empty. A frame's hashes are logged when its slot comes back, two frames
  later. Diff the logs of two runs to find
  the first image and the first frame that differ. `HashKind::Compare` counts the texels where
  two images differ; `Where` and `Range` give their bounding box and their values. Running a
  pass twice in one frame and comparing the two outputs shows whether the pass itself is
  unrepeatable or one of its inputs is. The syncval layer sees nothing that goes through a
  buffer's device address, and little through bindless indices: its silence does not clear a
  hazard here.
- **The shading's own inputs (#277):** `FORGE_HASH_RESOLVE=1` logs ("resolve hashes"), each
  frame, hashes of what the resolve reads besides those images: the visible list, the pages and
  their table, the sky's light and its table, the probes' data and regions, the probes' rays as
  traced this frame (#437: whether two runs part in the rays or in the blend after them), the
  far rooms' table, the instance table and the clouds' shadow; then of the scene colour after
  each shading pass. With
  `FORGE_HASH_TILES=PATH` it also appends to PATH a hash per 8×8 tile of the standard pass's
  colour, frame after frame (a frame is width/8 × height/8 words): `cmp -l` of two runs' files
  gives the first frame and the tiles that differ. Buffers hash whole, unused tails too: the
  visible list's tail shares its memory with the bloom and differs once the frames do.
- **A pass can shade the same inputs two ways: the multiply-adds (#277).**
  - **What it looked like** (NVIDIA 617.42, RTX 5070 Ti):
    - From a random frame on, one run's `shading/standard` gave another colour on some pixels,
      with every input hashing alike before and after the pass.
    - The same pass dispatched twice in one frame could give two different outputs, even alone
      between full barriers on one queue.
    - The same images came back each time (the dominoes' 33 px at frame 900, the same on
      different days): two fixed ways, not noise.
  - **Why:** Vulkan lets a driver fuse a multiply and an add into one rounding unless the
    operation is decorated `NoContraction` (D-016).
    - The driver keeps two variants of a pipeline, and timing picks which one runs.
    - #71 found the same in the ballad's motion pass (`docs/demos/asteroids.md`). There, the
      starfield's exponentials keep two results even when precise, so #71 stays.
  - **The fix:** the shading's entries and TAA's three compile with `-fp-mode precise`
    (`PRECISE_ENTRIES` in `crates/forge-gpu/src/shader.rs`), which decorates every operation.
    - Every run then agrees: 22 pairs on both paths, with and without occlusion, and three runs
      at once over 449 frames.
    - It costs about 3 % of the shading's time.
    - `FORGE_FP_PRECISE=1` compiles every entry precise; a list of words, only the entries whose
      name holds one.
  - **What looked like causes and wasn't:** each of these hid it for a while by changing the
    compiled code or the timing, never the arithmetic:
    - giving the clouds' shadow an image of its own (f7099e9);
    - skipping one of the shading's reads;
    - reading through another descriptor array;
    - the serial frame's barriers.
  - **What found it:**
    - three runs at once, where the odd run per frame shows when each turns;
    - the pass run twice per frame;
    - `FORGE_FP_PRECISE` with a list of entries, to find which passes need it.
  - **When a pass parts so again,** try `FORGE_FP_PRECISE=1`, then narrow it with words.
- **`lerp` escapes precise mode (#281).** Slang compiles `lerp` to GLSL.std.450's `FMix`, which
  `NoContraction` does not reach, and the driver's two variants evaluate it two ways.
  - **What it looked like:** in the lab's smoke yard at night (`--time-of-day 1.5`, the lamps'
    filter on), two runs at once parted on one pixel, (388, 591), by one code in 23 of 68 pairs.
    Every hashed image was alike, TAA's history and the bloom included: the display pass
    (`temporal/sharpen`, precise since #277) made two outputs from one input.
  - **Why `FORGE_FP_PRECISE` misled:** with the post passes precise it still parted (2 of 6);
    with every entry precise it stopped (#270: 0 of 6), because the whole image moved and the
    pixel left its rounding edge. A switch that changes every pass's rounding proves nothing.
  - **What found it:** `FORGE_HASH_SHARPEN=1`, then the display pass cut down to each part in
    turn (shaders compile at run time): the history alone and the bloom alone hashed alike in
    every pair, their `lerp` parted in 6 of 10, the same mix written out in none of 12.
  - **The fix:** the display path mixes with `lerp_exact` (`shaders/exact.slang`,
    `(b − a) t + a`): taa.slang's `shown_at`, tonemap.slang, aces2.slang's tables and
    local_exposure.slang. The pass's SPIR-V holds no `FMix`; 16 hashed pairs and 30 plain ones
    then agree. The other precise entries still hold some (#282).
  - **Check an entry:** `spirv-dis cache/shaders/<file>@<entry>@O2p@*.spv | grep -c FMix`.
- **The probes' rays and the glass's come out one of two ways on the laptop (#437, #439).**
  - **What it looks like** (RTX 5060 Laptop, driver 621.47): of the village's walk, about one
    run in three with the default frame ends a level off the others on some 50,000 scattered
    pixels (27 over 2 levels). No frame before the 39th parts.
  - **Where:** in the probes' rays (`gi/probe rays`: about 150 probes of 11,574 hold another
    map that frame, in every cascade) or in what is drawn between the sky's compose and the
    anti-aliasing (the glass's requests, draw and rays, the fog), with every hashed input alike.
    A frame's rays have two fixed outputs: runs that leave the usual one in the same frame hold
    the same other one, and come back to the usual one in later frames. Traced twice in one
    frame, the two traces mostly agree and sometimes differ. It is #277 again, in two passes off
    the precise list.
  - **`-fp-mode precise` does not end it:** with the probes' entries, the glass's rays and the
    far rooms precise (the probes' rays a third slower), 8 runs of 32 still parted. The
    decoration reaches neither `lerp` (#281) nor the exponentials (#71), and nobody has looked
    for the operation.
  - **What it is not:** the page streaming, the CPU's per-slot tables (`FORGE_WAIT_IDLE=1` does
    not stop it), a wait between queues (the serial frame parts too), the rooms' grids, the
    window's title (#453).
  - **What to do there:** run both sides of a 0-pixel A/B on a moving view with `FORGE_ASYNC=0`
    (the same image; 2 odd runs of 52 against 15 of 50), and repeat a run that differs before
    believing it: two odd runs never agree, so two runs that agree are the usual one.
  - **Not known:** whether the main machine's runs part there at all.
  - The counts, the scripts and the twice-traced rays' patch: `reports/2026-12-23-capture-noise/`.
- **A scripted run leaves the window's title alone (#453).** On the laptop the caption's
  changes cost a frame of about 0.4 s nearly every second: 300 frames of the village's walk
  took 11.2 s with them and 9.4 s without (nine or ten such frames, then four or five, which
  have another cause). The demo's line still goes to the log every second.
  `FORGE_NO_TITLE=1` leaves the title alone in a played run too.
- **A pass whose output feeds a history is a compute pass (#161).** As fullscreen draws, TAA's
  motion vectors and resolve came out one of two ways on the serial frame, from the same inputs
  (an fp16 step on up to a fifth of the pixels), whichever way the timing fell; the history kept
  the difference. Dispatched, they repeat to the bit. A draw whose output is only shown (the
  display, the sharpening) changes one frame at most.
- `FORGE_SHADER_STATS=<text>` logs what the driver compiled for each compute pipeline whose
  entry point holds the text (`1` for all): on NVIDIA the registers, the local and shared
  memory and the binary's size (`VK_KHR_pipeline_executable_properties`, #111; the local
  memory's low 32 bits are its bytes). A pass's registers set how many of its warps an SM
  holds. NVIDIA's driver may also spill registers to shared memory, which shows as shared
  memory the shader never declared; it did not for a shader using groupshared memory or wave
  operations.
- **A result that moves with a constant but not with a comment: suspect the driver's own cache**
  (#397). NVIDIA's driver keeps compiled pipelines on disk (`%LOCALAPPDATA%\NVIDIA\GLCache`), one
  file pair per exe name, and one of them can hold a wrong binary. A comment-only edit gives
  byte-identical SPIR-V, so it reaches the same entry.
  - **The sign:** a start whose pipelines take 50 ms instead of about 18 s is a cache hit.
  - **The cold checks:** run a copy of the exe under a new name, or change a constant in its 6th
    decimal. A demo's shaders stay its tree's, so a copy needs no other setup.
  - **The comparison:** `FORGE_SHADER_STATS` for both runs; the flag does not change which entry
    is used. A wrong binary stands out by its registers, its binary's size and its shared memory.
  - **Not a check:** `__GL_SHADER_DISK_CACHE=0` does not turn this cache off on Windows.

## Sessions handed over: a fresh local session or a cloud session

- **Where to start:** `CLAUDE.md` holds the rules and the owner's standing preferences.
  `docs/ROADMAP.md` §"Checkpoint 2" holds the order of work, and the issues hold the tasks.
  Claude's auto-memory stays on the owner's machine, so anything a session must know lives in
  these files.
- **Local session:** it works as above, on `main`, one issue at a time.
- **Cloud session:** it has no GPU. It can build, test, lint and format exactly as CI does,
  write docs and research, and do CPU-side work with unit tests. It cannot run a demo, a
  capture or validation. So:
  - Changes that need no GPU (docs, research, tools, CPU code covered by tests) follow the
    local rules and may be pushed to `main` once CI's checks pass.
  - Changes to rendering or shaders go to a branch, `cloud/<issue>-<slug>` (or the branch the
    cloud harness assigns, `claude/<name>`), pushed without a pull request, and the issue gets
    a comment saying what is left to verify. The owner, or a local session, runs the
    verification batch, commits its report to the branch (`tools/report.sh`, step 6 above) so
    the cloud session can read the outcome, and brings the branch into `main`.
  - Research runs as one agent at a time, as locally.

## Review and merge

- Every PR gets an automated review from a separate session (`/code-review --comment` on
  the PR) and the owner's read. Findings are fixed in the PR branch; the reviewer re-runs.
  The Claude GitHub App is not installed (it needs an API-billed key, issue #14).
- The owner merges (squash) or says "merge" and the process session merges. Once the flow
  is on, sessions stop pushing to `main` even though the admin bypass would let them.
- CI (`.github/workflows/ci.yml`) builds, tests, lints and checks formatting on Windows and
  Linux; GPU demos and captures run on the owner's machine, not in CI. Since 2026-10-11 (the
  owner's call, to shorten the wait) CI builds and tests the engine crates and the tools only:
  the demos' tests run in the local gate (`tools/verify.sh`), and CI's Clippy still checks
  that the demos compile.

## Context hygiene

- One issue per session keeps context small; long tasks are split into issues, not into
  long sessions. `/compact` when a session gets long; `/export` a transcript to attach to an
  issue if the reasoning matters later.
- What must survive across sessions lives in files: `CLAUDE.md` (rules), `docs/` (facts,
  numbers, decisions), the issue and PR text (why). Claude's auto-memory holds the owner's
  preferences and machine facts, not project state.
