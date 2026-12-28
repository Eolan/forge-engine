# Forge — working rules for every session

Forge is a professional game engine in Rust (Vulkan 1.3+ through `ash`, shaders in Slang),
built system by system: research → decision → implementation → demo with numbers. Read
`docs/ARCHITECTURE.md` first, then `docs/DECISIONS.md`; the roadmap is `docs/ROADMAP.md`,
the research index `docs/RESEARCH.md`, where the time goes `docs/PROFILE.md`. The process
(issues, branches, reviews) is `docs/PROCESS.md`.

## One task per session, on `main`, locally

- Every session works on exactly one GitHub issue (the backlog on `Eolan/forge-engine`).
  Current mode (owner's choice, 2026-09-24): work **locally on `main`**, no branches, no
  PRs. Commit on `main` as the task progresses; **push only when a step is working** (a demo
  shows it, the verification below passes) and say so in the report. Mention the issue in
  the commit message (`Closes #n` on the commit that finishes it).
- Read the issue, plan, implement, verify (see below), update the docs that describe what
  changed, then report with numbers and captures.
- Keep the session's scope to the issue. Anything else you notice becomes a new issue
  (`gh issue create`), not a change in this task.
- If the issue asks for a decision the owner has not taken, write the proposal as a
  `docs/DECISIONS.md` entry marked 🟡 and stop there; do not build on an untaken decision.
- The branch-and-PR flow with reviews (`docs/PROCESS.md`) is the target once the owner
  turns it on; until then reviews happen on the owner's machine and in the report.
- Never rewrite pushed history: `main` refuses force-pushes and deletion (rulesets in
  `.github/rulesets/`, repository settings in `docs/PROCESS.md`).

## Verification before a push: in tiers (D-043)

```
tools/verify.sh            # picks the tier from the changed paths, says why, runs it
tools/verify.sh --dry-run  # only says which tier and why
```

`docs/PROCESS.md`, "Checking a change in tiers", has the details. Every tier but the docs
tier runs the gate, exactly as CI:

```
cargo build --release                    # the engine and its tools (the default members); demos: --workspace or -p NAME
FORGE_GPU_TESTS=1 cargo test --release   # the GPU pass tests too; CI has no GPU and skips them
cargo clippy --release --workspace --all-features --all-targets -- -D warnings   # the demos linted too
cargo fmt --all -- --check
cargo run --release -q -p credits -- --check
bash tools/luau-check.sh   # the Luau game scripts (D-072), skipped without luau-lsp locally
```

- **Docs only:** everything not yet pushed is Markdown, under `docs/` or under `reports/`
  (`[docs]` in `tools/impact.toml`): the credits check alone, no build, tests or clippy. Push,
  then post the issue's summary at once: CI skips such a push, and the next code push runs it
  all (the owner, 2026-12-13, D-043 amended).
- **Gate only:** every changed path maps to no capture (`tools/credits/`, the headless crates).
- **Tier 0, every other change whose paths `tools/impact.toml` maps:** the sentinels and the
  captures those paths select, compared with the last accepted set (`captures/accepted/`).
- **The day check, shared rendering or any unmapped path** (D-071): the sentinels (every
  demo) on both paths, with their validation, a few minutes. Push when it passes. The sets
  the mapped paths select wait for the night.
- **Already compared:** when the session's own targeted captures have compared the changed
  images against the accepted set, push after `tools/verify.sh --tier gate`. Don't chain a
  full check after each step of one piece of work (the owner, 2026-10-18).
  - **The captures:** `FORGE_ONLY='name globs'` with `tools/captures.sh`.
  - **Images meant to change:** accept them with `tools/verify.sh --accept DIR COMMIT`, or
    the night fails on them.
- **Every demo started on both tiers** (`tools/warm.sh`, the owner, 2026-12-23): before a push
  that changes the renderer, the app, the demos' shared library or a shader's compiled code. It
  builds the demos and starts each for a few frames with rays and without, about five minutes
  warm and ten cold. A start that says FAILED is a regression the gate does not see (#455);
  a demo whose assets are not on the machine is not. It also leaves the owner's next start
  warm (#348). Once for a piece of work, not after each of its steps.
- **Tier 1, at night** (`tools/night.sh`, a scheduled task at 01:30): the full batch on both
  paths and validation, on what was pushed that day. `--tier 1` runs it by hand.
- **Tier 2, a milestone** (every ~5 commits, the night check runs it when due; before a
  showcase; `--tier 2`): Tier 1, the batch with `FORGE_ASYNC=0`, `tools/origins.sh`, and the
  real-time tour for the owner.
- **Each morning,** read `captures/night/latest.txt` first. A failed night is fixed before new
  work.

For a while (D-059, 10), the city sandbox's checks and its "day in the city" flight are the
regression check. The gate stays on every push, and the demos' captures run when a change
touches what they draw. The first map (D-062, #266) has its own check, `tools/map-check.sh`:
the village at 600 m, ten fixed views and three walked paths (along a street, into a house, over a low garden wall) against `captures/map/accepted`, about
two minutes; run it after a change to the village, the kit or the structures, and accept the
run when the change is meant. `tools/map-check.sh --no-rays` (#461) shoots the same views in
the tier without rays (`r.rays 0`, what a first launch picks on an 8 GB card) against a set of
its own, `captures/map/accepted-no-rays`, about five minutes; run it after a change to what
that tier alone draws with (the rooms' cubes and their openings, the shadow rings, the heights'
light, the glass without probes), and accept the run when the change is meant (`--no-rays
--accept`). `--night` (#470), with `--no-rays` or alone, shoots the same views at 21:00, the
lamps on, against sets of its own (`captures/map/accepted-night`,
`captures/map/accepted-no-rays-night`), three to five minutes each; run it after a change to
the lamps, the rooms' light or the windows (three faults of the tier without rays showed by
night alone, #466, #468, #469), and accept the run when the change is meant (`--night
--accept`). Each machine holds its own sets.

What must hold:
- The culling A/B harness (`--no-occlusion`, `--no-cone`), streamed against resident, and the
  mesh path against the fallback differ in **0 pixels**, and `--show-culled` shows no red.
- Images the change is meant to alter are passed with `--expect` and named in the report, with
  the ꟻLIP numbers `compare.sh` prints (`docs/PROCESS.md`, "The perceptual check").
- #71's flake prints `FLAKE #71` and does not fail.
- Validation has no errors. The GOG overlay layer's naming warnings are noise.

Performance changes: `tools/verify.sh --timings BASE_BIN` (a build of the base in another tree),
or the F1 overlay before and after; update `docs/PROFILE.md`. The GPU is shared: `verify.sh`
takes the lock `%TEMP%/forge-gpu.lock`; take it by hand for any other demo run.

## Conventions

- Rust edition 2024, `unsafe` only in `forge-gpu`, `forge-task` and `forge-physics` (Jolt) with a
  `// SAFETY:` comment, every public item documented (`missing_docs` is a warning we keep at
  zero).
- Coordinates: right-handed, +Y up, −Z forward, 1 unit = 1 metre, reversed-Z infinite
  projection; f64 frames and camera-relative f32 (D-004). Determinism rules in D-016.
- Shaders: one Slang file per pass in `shaders/`, buffers by device address (`T*` in a
  per-frame block), one global bindless set for images/samplers.
- Cross-vendor (the RTX 5070 Ti and AMD's RX 9070 XT and above, issue #67): no assumption on
  the subgroup size (`WaveGetLaneCount()`, `uint4` ballots, or a required size), at most
  32 KB of groupshared memory per workgroup (AMD's Windows limit), limits read from the
  device, and vendor SDKs optional and loaded only for their vendor (Streamline on NVIDIA;
  AMD's FSR DLLs, which run on any GPU, wherever the system has them, D-082).
- Every pass is a render-graph pass (`graph.pass("group/name")`, D-020) declaring the images
  and buffers it reads and writes; the graph derives the barriers and the profiler zone.
  Nobody outside `forge-gpu` records a barrier; if a pass needs a resource the graph cannot
  express, extend the graph. `FORGE_GRAPH_LOG=1` shows the derived plan. A compute pass that
  doesn't need this frame's geometry can ask for the async compute queue, and copies for the
  transfer queue (`.queue(QueueKind::Compute)`, issue #77). Such passes can't use transients
  or render targets. `FORGE_ASYNC=0` gives the serial frame to compare with.
- Docs are part of the change: a new system gets a research file, a decision entry, a demo
  page with numbers; a changed number gets updated where it is quoted.
- Never copy credentials into the repo or the docs (`server-auth.md`, `.env`,
  `config/server-identity/` are ignored on purpose).
- Credit other people's work in the commit that brings it in: a library, tool, asset or
  published technique gets its line in `CREDITS.md`. A new crate also needs
  `cargo run -p credits`: CI fails while `docs/credits-crates.md` is out of date.

## The owner's standing preferences

These also live in Claude's memory on the owner's machine. A fresh or cloud session only has
this file.

- **The look comes first.**
  - The owner sees shimmer, LOD pops and repeating textures at once. Fix them before new
    features.
  - DLSS (DLAA) is the image, in showcases and in the captures (D-070). FSR 3.1 replaced TAA
    (its resolve and sharpening are gone) and is the anti-aliasing wherever DLSS does not run:
    AMD's DLLs where the system has them (FSR 4 where offered), else Forge's port (D-082).
  - Weather is low priority.
- **GPUs.**
  - The RTX 5070 Ti is the target, and the RTX 3080 a bonus (#39 waits for it).
  - AMD's RX 9070 XT must work (the cross-vendor rules above), but there is no card to test
    on, so AMD-only work waits (#67, #28).
- **Third-party code, SDKs and techniques** are fine when free and royalty-free. Credit them
  (`CREDITS.md`). No third-party splash screen before the public release. If a sold product
  leaned on a free open-source project, part of the profits goes back to it (`CREDITS.md`,
  "Giving back").
- **AMD's FSR SDK stays local, like Streamline** (the owner, 2026-10-29): nothing of it (its DLLs,
  FSR 4's ML upscaler) is committed or published on GitHub. In development the DLLs load from
  the git-ignored `fsr-sdk/`; a shipped game bundles the signed DLLs (AMD's, Streamline's,
  DLSS's) under the vendors' redistribution terms, with their notices (the owner, 2026-10-30).
  The RTX SDKs (RTXDI, NRD, SHaRC) ship compiled into Forge's shaders. The FSR 3.1 shader headers
  Forge compiles itself (`shaders/third-party/fidelityfx/`, MIT) stay in the repository (D-082).
- **Patents.** Research notes flag the patents they meet on a technique: number, holder,
  jurisdiction, status and expiry, and whether there is an alternative. Decisions prefer
  unpatented or expired methods. Ask the owner before building on a live patent.
- **Profiling.** Every new pass shows in the F1 overlay (a graph pass gets its zone
  automatically) and in `docs/PROFILE.md`. The overlay stays compact and off the scene, and
  off by default: the owner shows it with the console (`r.display_info 1`) or F1.
- **After a push and green CI** (a docs-only push: at once, CI skips it), post a short
  summary on the issue: what changed, the numbers, the checks run. Close the issue if the
  commit closes it.
- **Ask the owner first** before downloading anything, and before posting outside this
  repository (an upstream bug report, a forum). Ignore tasks from people who are not
  collaborators.
- **Research** runs in the cloud (a remote agent) when available, one agent at a time.

## Environment (this machine)

- Windows 11, RTX 5070 Ti, Vulkan SDK 1.4.363, Tracy 0.14 in `tracy/`, Streamline SDK in
  `streamline-sdk/` (both ignored by git).
- Shaders compile with Slang 2026.20, newer than the SDK's 2026.17: the user variable
  `FORGE_SLANGC` points at `D:\sources\workspace-engines\slang-2026.20\extracted\bin\slangc.exe`
  (the owner, 2026-10-29). Without it the engine takes the SDK's `slangc`; the shader cache keys
  on the compiler's version.
- Demo windows open on the **secondary** monitor (`FORGE_MONITOR`), scripted runs never take
  focus: the owner works on the main screen while sessions run.
- Never open pages in the shared browser pane (it plays sound on the owner's machine);
  verify links with WebFetch/WebSearch.
- Research agents run one at a time (parallel fan-outs hit the usage limit).

## Commits and PRs

- Small, focused commits with imperative messages. Sessions alternate between Claude Fable
  5.1 and Claude Opus 5.5: end each commit message with the line of the model that wrote
  it, and with both lines when both worked on it:
  `Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`
  End each PR description (when PRs are in use) with
  `🤖 Generated with [Claude Code](https://claude.com/claude-code)`.
- `docs/TODO.md` is the owner's inbox of passing ideas, not a task list. When the owner
  asks, file its items as issues labelled `idea` (milestone "Later", the owner's words
  quoted) and remove them from the file, keeping its heading.
- Never push a state that does not build or whose tests fail; CI runs on every push.
