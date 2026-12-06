# Bayleaf in C#: a redesign

Status: **stopped, 2026-12-06.** The operator decided to stay with Rust. The port reached stage 4
(everything but compiling visual scripts to C#): 162 of 172 commands, the renderer and play mode with C#
scripts, each compared with the Rust engine. It is kept, whole and buildable, on the branch
`archive/csharp-port` (with `docs/csharp-port-handoff.md` there, on how to pick it up). The Rust tree is
back at the repository's root. What the port left in it: the golden-file tests in `tests/files` and
`tests/commands`, which now guard the Rust engine's formats and commands against regressions.

Why it stopped: what remained was the hardest part (the editor, about 21,700 lines of UI to rewrite in
another toolkit) with no gain for users yet; scripts that move objects ran up to about 45% slower than
Rust's, exported games under NativeAOT missed the stage 0 gate, the web player would have been weaker,
and the port gave up the script sandbox, the shared craft-libs and current wgpu. The rest of this
document is the design as it stood, with paths of the C# tree as they were on that branch.

## What is decided and what is not

- **Target:** C# 14 on .NET 10, the long-term-support release (supported to November 2028). C# 13
  (.NET 9) is at the end of its support. .NET 11 with C# 15 came out on 10 November 2026 with two
  years of support; its union types would map the engine's Rust enums more closely, so moving to it,
  or to the next long-term release (.NET 12), is a later, separate change.
- **This departs from the Craft rules.** AGENTS.md rule 11 says apps SHOULD be Rust only, and rule 9
  that shared code lives in storytold/craft-libs. Bayleaf is not a member of the suite (`vision.md`), so
  the departure is ours to record; it is recorded here and, when the port starts, in AGENTS.md's
  `## This repository` section. What we lose: craft-ui, craft-fonts-build, craft-markdown, craft-flow,
  craft-audio, craft-audio-dsp, craft-mesh, craft-exr, craft-dds and the suite's egui and winit forks,
  with every fix the suite makes to them later. Code of ours in those libraries may be ported to C#
  (it keeps its notices); nothing else may be copied.
- **What stays exactly as it is:** the principles in `vision.md` (engine first, opt-in modules, one
  runtime for edit and play, headless parity, clean room), the command ids and their JSON parameters
  and results, the automation confinement (rule 18), and every file format (`.bscene`, `.bprefab`,
  `.bscript`, `.banim`, `.btimeline`, `.bshape`, `.bdata`, `.blight`, `.bimport`, `.build` and the
  rest), with the same `VERSION` numbers. A project made in the Rust editor opens in the C# one and
  back, with no conversion.
- **Compatibility with old projects may go (the operator, 2026-11-26).** The C# engine reads and writes
  today's formats as the Rust one does, which the parity tests keep checking while Rust is the
  reference. Where keeping older projects working costs more than it gives (reading old format
  versions, moving old data on open, `.wasm` scripts, a format that a C# design does better), the C#
  engine may drop it: it then refuses the old file with a message that says what to do, the parity
  test of that case is removed in the same change, and the change says so. Today's files of the
  examples keep opening in both engines until stage 8.
- **Decided by the operator, 2026-11-26:** game scripts are C# only (with visual scripts compiled to C#);
  there is no WebAssembly script module, so the Rust tree's `.wasm` scripts are rewritten in C# when their
  games move. The web player stays, on .NET's WebAssembly build, at the cost named under Risks.

## Why it can work, and what it costs

The script benchmark showed that the language was never the bottleneck: the same runtime in C++ and
in Rust runs at the same speed, and the gains came from the data layout (`runtime-rebuild.md`). C#
can keep that layout (structs in arrays, `Span<T>`, no allocation per step, NativeAOT for the
player). What it adds is a garbage collector, whose pauses a frame loop must avoid by not allocating,
and bounds checks the compiler does not always remove.

The cost is the size of the engine: about 80,700 lines of Rust (editor UI 21,600; engine 16,200;
script host 14,400 and SDK 3,800; render 5,600; scene 4,700; the rest under 2,100 each) and 1,000
lines of WGSL, which carry over unchanged. Every part is written again; tests are ported as
behaviour, not line by line.

## Layout

One solution, `Bayleaf.slnx` at the root, with one project per layer's part. A project may reference only
projects in lower layers; `tools/Bayleaf.Check` (the `xtask` of the C# tree) checks the references,
the licences and the deny settings, as `cargo xtask layers` and `licences` do now.

The C# tree is the repository's root (`src/`, `tests/`, `tools/`, later `apps/`); on the operator's word of
2026-11-26 the Rust tree moved to `rust/` (its workspace, crates, apps, xtask, scripts and benchmarks), where it
stays buildable and takes fixes until stage 8 removes it. `examples/`, `assets/` and `docs/` are shared.

| Layer | Projects |
|---|---|
| L0 | `Bayleaf.Core`: ids, handles, results, math (`Double3` for positions, since `System.Numerics` has only `float` vectors); `Bayleaf.Script.Sdk`: what game scripts are written against, referring to nothing but .NET |
| L1 | `Bayleaf.Ecs`: archetype storage, queries, schedule, the thread pool option |
| L2 | `Bayleaf.Scene`, `Bayleaf.Assets`, `Bayleaf.Graph`, `Bayleaf.Interface` (namespace `Bayleaf.GameInterface`) |
| L3 | `Bayleaf.Render`, `Bayleaf.Animation` (L3 as in the Rust tree) |
| L4 | `Bayleaf.Script`, `Bayleaf.Gameplay`, `Bayleaf.Streaming`, `Bayleaf.Physics`, `Bayleaf.Audio`, `Bayleaf.Particles` |
| L5 | `Bayleaf.Engine`: session, command registry, undo, play mode |
| L6 | `Bayleaf.Editor` (the editor's UI), `Bayleaf.Automation` |
| L7 | `apps/Bayleaf` (editor), `apps/Bayleaf.Cli`, `apps/Bayleaf.Player` |

- **Opt-in modules.** A cargo feature becomes its own project, which the engine does not reference;
  an app turns a module on by referencing it and registering it at start (`Engine.Use(new
  PhysicsModule())`). The core builds and runs with none of them, which a test project without them
  checks. A play-mode module implements `IPlayModule` (in `Bayleaf.Scene`, so modules of L4 can), and
  play mode calls it through `IPlayWorld` (the scene, placing prefabs and adding scenes with their
  scripts, reading files through the confinement, ending the game); `session.Use(new
  GameplayModule())` turns one on, and `bayleaf-cli` turns on gameplay and streaming as the Rust CLI
  builds them in. The parity tests run without modules, as the Rust engine's run without features.
- **Interop.** Native code (wgpu-native, SDL3) is reached only through `Bayleaf.Native`, the one
  project with `AllowUnsafeBlocks`; each `unsafe` block keeps a `// SAFETY:` comment. Every other
  project is safe code.
- **Code rules.** Every project: nullable reference types on, warnings as errors, the .NET analyzers
  at their recommended level, no suppressions (rule 13). Expected failures are results, not
  exceptions; an exception that escapes non-test code is a bug, as a panic is now.
- **Tests.** One test project per project (rule 30), xUnit v3 on Microsoft.Testing.Platform
  (`global.json` picks it; run `dotnet test --solution Bayleaf.slnx`). The editor's
  tests run headless (see Editor), as the egui_kittest tests do now. The test platform reports usage to
  Microsoft unless `TESTINGPLATFORM_TELEMETRY_OPTOUT=1` (or `DOTNET_CLI_TELEMETRY_OPTOUT=1`) is set, as the
  `dotnet` command itself does.

## Data and speed

- Components are structs stored in arrays per archetype; queries hand out `Span<T>`. Nothing in a play
  step allocates once it has warmed up, which a test checks with
  `GC.GetAllocatedBytesForCurrentThread` (the step allocates nothing after the first frames).
- The play runtime keeps what the Rust rebuild reached: packed arrays per object place, one pass to
  fill and read script data, writes through kept keys (`Scene.Key`, `Scene.SetTransform`).
- The editor and play mode run on the JIT, with tiered compilation and dynamic profile-guided
  optimisation. The GC runs in `SustainedLowLatency` during play.
- The exported player: NativeAOT gives one native file, no JIT and a fast start, but stage 0 measured
  it 1.3 times slower than the JIT on the same code, since it compiles without the run's profile. So
  stage 7 measures both for the player: NativeAOT (with a profile collected from a run, if that
  closes the gap) and the JIT with ahead-of-time compiled startup code (ReadyToRun), and picks by
  the numbers.

## Rendering

The renderer keeps its design: `extract` turns a scene into a GPU-independent `Frame`, which is drawn
through WebGPU. The WGSL shaders and the material graph's WGSL output stay as they are.

- WebGPU comes from **wgpu-native** (MIT or Apache-2.0, the C interface of the same wgpu the Rust
  renderer uses), through **Silk.NET.WebGPU** (MIT). Silk.NET's 2.x line is now updated only now and
  then, so the bindings are thin and kept in `Bayleaf.Native`; if they fall behind, we generate our
  own from `webgpu.h`.
  (Since stage 3 they have: the wgpu-native Silk.NET 2.23 carries is of wgpu 0.19's time, against the Rust
  renderer's wgpu 30. Everything draws alike, but nothing newer than that `webgpu.h` can be used.)
- Windows, input and the player's window come from **SDL3** (Zlib).
- `bayleaf-cli run --cmd scene.render` keeps writing a PNG without a window, and GPU tests keep
  skipping without an adapter unless `BAYLEAF_GPU_REQUIRED=1`.

## Editor

- **UI:** Avalonia 12 (MIT). It is the C# toolkit that reaches screen readers on all three desktops:
  UI Automation on Windows, NSAccessibility on macOS and AT-SPI2 on Linux. Standard controls come with
  their roles, names and states; our own drawn surfaces (graph view, keyframes, the scene view's
  gizmos) get automation peers of their own, as AccessKit nodes do now. Keyboard focus is the
  toolkit's focus, not a painted highlight (rule 21).
- **Docking:** dockable, resizable panels with stable widths, as now. A docking library is chosen at
  stage 6 (its licence checked then), or written.
- **Viewport:** the scene and game views are native child windows that draw with WebGPU, hosted in
  Avalonia. Avalonia cannot draw over a native child, so the views' overlays (gizmos, selection,
  labels) are drawn in the WebGPU pass, not as Avalonia controls.
- **Theme:** the tokens in `rust/crates/ui-egui/src/theme.rs` become Avalonia resources, with their
  contrast still tested (4.5:1 for text, 3:1 for controls).
- **Translations:** the craft-i18n catalogs (`common.tsv`, `bayleaf.tsv`) are read as now, through
  the same helpers (`Tl`, `Tc`, `Tid`, `Tf`, `Tn`), English as the key; the pseudo language stays in
  debug builds.
- **Tests:** Avalonia's headless platform runs the panels without a window: click by label, read the
  automation tree, check that keyboard paths have no trap.
- **Panels change state only through commands** (rule 14), as now.

## Scripts

This is the part that changes most, and the part that gains most.

- **C# scripts.** A game's scripts are a C# project against `Bayleaf.Script.Sdk`. The SDK's
  surface is Bayleaf's own and follows `script-abi.md`: properties declared and read into fields when
  they change, one update per object or one update over all of a script's objects (a span of script
  and transform pairs), messages, other objects, data files and the services. Its names are ours; we
  do not take another engine's class or method names.
- **In the editor**, scripts compile with Roslyn (`Microsoft.CodeAnalysis.CSharp`, MIT) into a
  collectible `AssemblyLoadContext`, so a change reloads without restarting; play mode keeps its rules
  (no undo steps, the file not dirtied, the scene restored on stop).
- **In an exported game** the scripts compile into the player with NativeAOT, and their calls into the
  runtime are ordinary calls on the same arrays. That is the Rust rebuild's stage 5, reached without
  a bridge.
- **Visual scripts** compile to C# source, which takes the same path: Roslyn in the editor, NativeAOT
  in a game. NativeAOT has no JIT, so one route that works in both is simpler than an expression-tree
  compiler for the editor and something else for games.
- **The sandbox is lost.** Scripts are WebAssembly modules now: isolated, with fuel and memory limits.
  A C# script runs in the process, and an `AssemblyLoadContext` is not a security boundary. So:
  - opening a project for the first time asks before running its scripts, as a code editor does;
  - limits on run time become a watchdog that stops play mode, not fuel;
  - a WebAssembly module that kept the sandbox (for mods and the Rust scripts written so far) was
    considered and turned down by the operator on 2026-11-26: scripts are C# only.
- **How the script host does it** (stage 4, `docs/script-sdk.md`; the choices below are for the
  operator to confirm):
  - *Consent* is session state, per project folder (`Session.ScriptsAllowed`). The editor's question
    and its menu give it through `project.scripts.allow`, which is disabled under automation, so an
    agent can never allow the scripts it would then run; `bayleaf-cli run|batch --allow-scripts` is the
    person's own word on the command line. Without it play mode runs the scene without its C# scripts
    and says so (the console, and `notRun` in `play.start`'s result) rather than refusing to play. The
    editor (stage 6) is to remember the answer per folder in the person's own settings; agents driving
    a running editor run what its person allowed.
  - *The watchdog*: the scripts run on a script thread of their own, and each play step waits for them
    at most `Session.ScriptTimeLimit` (2 s by default). A step that takes longer stops play mode (the
    scene comes back) and names the script that was running. .NET cannot stop a thread, so a script
    stuck in a loop keeps its thread until the program ends, holding only its own host and scene; a
    script that recurses without end ends the program.
  - *Compiling* every `.cs` file of the project folder into one assembly (so scripts share helpers),
    against .NET's assemblies and the SDK only, with no analyzers or generators of the project; what a
    script declares (properties as fields, their defaults as constants, its menu and events) is read
    from the compiler's symbols, so describing a script runs none of its code and needs no consent.
    A change to any file reloads all scripts (they share the assembly).

## The other parts

| Part | Today | In C# |
|---|---|---|
| Physics | Rapier | BepuPhysics v2 (Apache-2.0, to be confirmed): multi-threaded already; determinism for the same input and thread count to be checked by test before it is relied on |
| Audio | cpal, craft-audio | SDL3 audio output; our mixer and effects ported from craft-audio-dsp |
| glTF | Rust loader in `rust/crates/assets` | Our own reader, from the glTF 2.0 specification (`src/Bayleaf.Assets`, ported) |
| PNG, JPEG, EXR | `png`, `zune-jpeg`, craft-exr | Our own readers from the specifications (PNG through .NET's zlib; baseline and progressive JPEG within 3 per channel of the Rust output; OpenEXR without PIZ, B44 and DWA yet; a broken image's message is our own, not the Rust crates' wording, so parity batches use files whose problem our own code names); DDS and OBJ ported from our craft libraries (ported) |
| CLI | clap | System.CommandLine (MIT) |
| MCP | `rust/crates/automation` | a port of ours (800 lines); the official C# SDK (MIT) if it saves work |
| JSON | serde | System.Text.Json, with the same field names |
| Animation, particles, game interface, gameplay roles, streaming, graphs | Rust crates | ported as they are |

Not usable, because their licences are not on the Craft list: SixLabors ImageSharp (its own split
licence) and OpenAL Soft (LGPL). Every NuGet package's licence is checked against
`standards/licences.md` before it is added (rule 26); the ones marked "to be confirmed" have not been
yet.

## Stages

Each stage ends with its gate met and the Rust tree still the one users run, until stage 8.

0. **Measure first.** A C# copy of `rust/bench/runtime/rust` beside the C++ one, run on the same scene.
   Gate: the C# step within 1.5 times of Rust's (Rust: 0.24 ms at 20,000 objects, 1.2 to 1.3 ms at
   100,000), with no GC collection during the measured frames. If C# misses it, the port stops here
   and this document records why.
   *Done, 2026-11-26* (`rust/bench/runtime/csharp`, figures in `rust/bench/README.md`, "The same runtime in
   C#"): every checksum equal, no collection, no allocation in the timed steps. On the JIT the script
   step is 1.23 to 1.30 times Rust's and the whole step 1.11 to 1.26: the gate is met. As NativeAOT
   it is 1.60 to 1.63 and 1.36 to 1.59, just over the gate; see the player below. Reading the JIT's
   output found one fix the runtime needed (`Frame.Seconds`), so later stages keep timing their hot
   paths and reading the generated code.
1. **Core, ECS, scene, files.** Every file in the test projects reads and writes back the same as the
   Rust engine reads and writes it.
   *Done, 2026-11-26* (`src/Bayleaf.Core`, `Bayleaf.Ecs`, `Bayleaf.Scene`, with a test project
   each and `tools/Bayleaf.Check`). The files are the scene's own kinds (`.bscene`, `.blight`,
   `.bpost`, `.bshape`, `.bdata`, `.btimeline`); the other kinds belong to the stages that port their
   crates. Each file of `examples/` and `tests/files/` (all 27 component types, every kind of
   script property, version 1 and 16 scenes, duplicate keys, numbers from 1e-7 to 1e30, escapes and
   characters past U+FFFF, and 13 files that must be refused) is read and written back by both engines
   and compared byte for byte with `tests/files/expected/`, which the Rust test writes with
   `BAYLEAF_BLESS=1` and checks otherwise. To give the same bytes, `Bayleaf.Core.Json` writes and reads
   JSON as the Rust engine's library does: the same shortest digits and exponent form (`1e+20`), single
   precision widened to double in untyped values (`0.10000000149011612`), keys sorted by UTF-8 and the
   same rounding when reading decimals. Two differences remain, for a later stage: error messages that
   come from reading JSON are worded differently (the engine's own messages are the same), and the Rust
   reader's leniencies that no file uses (a struct written as an array of its fields) are not copied.
2. **Engine and commands.** Every command id with the same parameters and results, driven by
   `Bayleaf.Cli`. A parity harness runs the same command lists against both CLIs and compares what
   comes back. From here on, new features land in C# only; the Rust tree takes fixes.
   *In progress, 2026-11-26.* `src/Bayleaf.Engine` holds the session, the command registry with its
   undo steps (merged by key, as the editor drags), the automation confinement, and 162 of the Rust
   engine's 172 commands (play mode's 23 with stage 4 and `scene.render` with stage 3, below), with `project.scripts.allow` of its own: the scene's files, objects, hierarchy, components and scripts, its settings,
   lighting and post-processing assets, data files and shapes, Input Maps, projects and prefabs (with
   overrides, nesting and editing a prefab on its own) and keyframe animations (editing, the playhead's pose, recording, copying keys; their undo steps share the scene's history), the console, clearing saved values and splitting a scene into Streamed Areas (`src/Bayleaf.Streaming`, the opt-in module that streams them in play mode, is ported with its tests and waits for play mode), and the project's files (`asset.create`, `asset.list`, `asset.rename`, `asset.delete`; for now without a Recycle Bin, so a delete needs `permanent: true`; kind `script` is a C# script), what a file is and holds (`asset.info`; a visual script's properties are the ones its graph declares, a `.wasm` module is not described, since the C# engine's scripts are C#, and a `.cs` script lists the properties its source declares), the graph editor's commands (`graph.*`: material graphs, visual scripts and animation states, several open at once, their edits undo steps in the scene's history; a visual script's problems say it is not compiled, until the script host compiles visual scripts to C#), making an image an object's look (`scene.image.apply`), and bringing files in (`asset.import` with its import settings, `asset.importSettings.get`/`.set`, `scene.file.place`; until sound is ported a sound is checked only for its size, as the Rust engine does without its `audio` feature), and editing game interface layouts and their style files (`ui.layout.*`, `ui.element.*`, `ui.style.*`), and skeletal animation outside play mode (the `animation.*` commands on a player the first command makes for an object, the editor's preview that scrubs and plays a clip, `Session.Animate` moving previews on, and the poses the views will draw; what Rust does only while playing, a Model Animation's own clip or animation states, root motion, clip events and scripts' animation, runs in play mode since stage 4; joint places agree to the bit except where a turn is interpolated, which the Rust engine does with glam's approximate arc cosine and sine, so the last digit can differ and the batch reads joints where no turn is interpolated). `apps/Bayleaf.Cli` runs `commands`, `run` and
   `batch` as the Rust CLI does. The other 10 are listed with the Rust engine's id, label, menu,
   shortcut, params and prompt, but disabled with a reason, until their part is ported
   (`src/Bayleaf.Engine/Pending.json` is the Rust engine's list): sound (`audio.*`), physics'
   `physics.raycast`, export and the profiler. The harness: each batch in `tests/commands/` runs in both engines' tests
   (`rust/crates/engine/src/parity_tests.rs`, `tests/Bayleaf.Cli.Tests`), as `bayleaf-cli batch` runs
   it, and what comes back (folders as `$root`/`$out`, ids as `<id N>`) is compared with
   `tests/commands/expected/`, which the Rust test writes with `BAYLEAF_BLESS=1`. A difference kept on purpose
   is listed, with why, in `tests/commands/differences/known.json`: the C# test checks this engine's value
   there and compares the rest. All 89 batches agree,
   and every ported command lists the same as in Rust, but for what `tests/commands/differences/listing.json`
   says (C# scripts' `script.new` and `script.build`, and the C#-only `project.scripts.allow`). The automation port is done (`src/Bayleaf.Automation`):
   `bayleaf-cli mcp` serves every command as a tool over stdio, refuses to start without both automation
   roots, and can drive a running editor through its loopback control channel (token file, owner-only),
   with the Rust crate's tests.
3. **Rendering.** `scene.render` images of the test scenes close to the Rust ones (a difference
   threshold, not exact pixels).
   *Materials ported, 2026-11-26* (`src/Bayleaf.Render`: the material node catalog, the compiler to
   the WGSL `surface` function, and the material library). Every `.bmaterial` file compiles to the
   same WGSL, byte for byte, and the catalog matches the Rust one in every detail
   (`BAYLEAF_BLESS=1 cargo test -p bayleaf-render parity_tests`).
   *Renderer ported, 2026-11-26; the gate is met.* `src/Bayleaf.Render` now holds extraction (a scene,
   its files and the engine's animation poses to a GPU-independent `Frame`: draw items with their
   models, parts, skins and images, lights, camera, sky, fog, shadow settings and post-processing,
   picking and bounds), the built-in shapes, and the WebGPU renderer (shadow maps for suns, cascades,
   spot and point lights; instanced opaque draws, material outlines, the grid, transparent and additive
   items; GPU and CPU skinning; bloom, tone mapping, colour adjustment and lookups, vignette, depth fog,
   ambient occlusion and antialiasing; the selection outline; headless read-back). It draws with the Rust
   tree's WGSL, embedded from `rust/crates/render/src/shaders` (one copy; it moves with stage 8).
   `src/Bayleaf.Native` (L0, the one project with unsafe code) wraps wgpu-native, through
   `Silk.NET.WebGPU` 2.23.0 and `Silk.NET.WebGPU.Native.WGPU` 2.23.0 (both MIT; wgpu-native MIT or
   Apache-2.0), in safe types, and keeps validation errors no error scope catches instead of letting
   wgpu-native end the process. The wgpu-native it carries is an older one (its `webgpu.h` is of early 2024,
   wgpu 0.19's; it reports no version) while the Rust renderer is on wgpu 30; the shaders and every material compile on both. `scene.render` is
   ported, with the project's graphics settings, the camera object's post-processing and the poses of
   the animation previews. Checked: the Rust renderer's behaviour tests, ported (`tests/Bayleaf.Render.Tests`,
   on the GPU, skipping without one unless `BAYLEAF_GPU_REQUIRED=1`); each scene of `examples/` and
   `tests/files` extracts to the frame the Rust engine extracts (`*.bscene.frame.json`, written by
   `-p bayleaf-render parity_tests`; counts, flags and names the same, every number within a millionth
   of its size); and `scene.render` draws five scenes (the demo, the showcase project, and the test
   files with every component, an old environment and the first format) at 192 by 108 close to the
   Rust engine's pictures (`tests/files/expected/renders`, written by `BAYLEAF_BLESS=1 cargo test -p
   bayleaf-engine parity_tests`). The limit is per colour channel, out of 255: at most 1.0 on average
   over the picture and 64 in the pixel that differs most. Both engines run the same shaders in the same
   order, so on one machine the pictures should differ only by rounding; another GPU or driver changes
   them by a level or two across the picture and by part of the contrast at an antialiased edge, which
   the largest-pixel limit allows, while a missing light, shadow, model, texture or effect moves the
   average by far more than 1.0 or a pixel by far more than 64. Measured on the machine that wrote the
   pictures: every channel of every scene the same, mean 0.000 and largest 0. What waits: the GPU's own
   time per frame (the profiler's), since this wgpu-native does not say how long a timestamp tick is;
   drawing into a window and the editor's viewport, with stage 6; the poses play mode gives (animation
   states, root motion, clips scripts play), with stage 4: the renderer draws whatever poses the
   session holds, and a Model Animation's clip at the frame's time.
4. **Scripts.** C# scripts and visual scripts, hot reload, play mode. Gate: the script-step figures
   of `runtime-rebuild.md` at 20,000 and 100,000 objects, no worse than the Rust engine's at the time.
   *Visual script catalog ported, 2026-11-26* (`src/Bayleaf.Script`: every node kind, the pins their
   settings give them, the upgrade of older files and the Inspector check); `.bscript` files and the
   catalog match the Rust engine's (`-p bayleaf-script parity_tests`). Compiling them to C# comes next,
   on the script host below.
   *C# scripts and play mode ported, 2026-11-26* (`docs/script-sdk.md`). `src/Bayleaf.Script.Sdk` is what
   scripts are written against; `src/Bayleaf.Script` compiles a project's `.cs` files with Roslyn into a
   collectible load context, reads what each declares from the source, reloads on change and runs them
   on a watched script thread; `src/Bayleaf.Engine` has play mode and its 23 commands with the Rust
   engine's rules (no undo steps, the file not dirtied, the scene put back on stop), the keyframe and
   skeletal animation players, interfaces in play, saved values, Input Maps, and the gameplay and
   streaming modules through `IPlayModule`. Physics, sound and particles stay for stage 5: their
   commands are pending, and scripts' calls to them do nothing and say so. The examples' Rust scripts
   are in C# in `scripts/`. The Rust engine's play tests run as C# behaviour tests, and 23 play-mode
   batches agree in both engines' parity tests (scenes without scripts, which both run).
   *The gate, measured 2026-11-26* (`bench/scripts`: rust/bench's scene, its scripts in C#, the script
   step `ScriptHost.Update`, release build on the JIT, medians of three interleaved runs; this computer
   was busy with other programs, a game among them, and single runs differed by up to half). The Rust
   engine's figures are those of `runtime-rebuild.md` (20,000: a quiet morning; 100,000: worked out from
   the ratios that stage 4 gives against stage 3's figures), not rerun here:

   | Script step (ms) | C#, 20,000 | Rust, 20,000 | C#, 100,000 | Rust, 100,000 |
   |---|---:|---:|---:|---:|
   | Three empty scripts | 0.24 to 0.29 | 1.2 | 4.3 to 4.4 | about 6.6 to 6.9 |
   | Spin, bob, follow, a step per object | 4.9 to 5.1 (3.1 at best) | 4.0 | 20.5 to 23.4 (16.2 at best) | about 15 to 24 |
   | The same, each stepping many | 2.9 to 3.2 (2.3 at best) | 2.2 | 14.3 to 17.4 (12.1 at best) | about 11 to 14 |

   No collection and no allocation in the timed steps (a test checks the step allocates nothing). The
   gate is met for the cost of running scripts (the empty ones, 4 times faster at 20,000) but not shown
   for scripts that move their objects: under this load they run up to a quarter slower than the Rust
   figures at 20,000, and within or at the top of the Rust range at 100,000. A fair verdict needs both
   engines run in turns on a quiet computer (`rust/bench` with `--full-load`, and `bench/scripts`); what
   is left in the C# step is the scripts' own calls (about 25 ns per object for a pose read and written)
   and writing the moved transforms to the scene (about 35 ns each).
5. **Physics, audio, animation, particles, game interface, gameplay, streaming.** Their behaviour
   tests ported and passing.
   *Animation ported, 2026-11-26* (`src/Bayleaf.Animation`: clips, motions, players, animation states
   with their node kinds and compiler). Each `.banim` file of `tests/files` is read with the animation
   states' catalog, written back, compiled and run on the arm fixture in both engines, and compared with
   what the Rust engine writes (`BAYLEAF_BLESS=1 cargo test -p bayleaf-animation`). The `animation.*`
   commands and the editor's previews are in the engine (stage 2); play mode (stage 4) makes and
   steps the players, with the Rust engine's play tests (a Model Animation's clip and animation
   states, clip events to scripts, root motion, scripts' clips and joints).
   *Gameplay ported, 2026-11-26* (`src/Bayleaf.Gameplay`, an opt-in module like streaming: Player
   Control's steering and following camera, Game Rules' start, respawn and time limit), with the Rust
   behaviour tests; play mode applies them through `GameplayModule` (Game Rules and the following
   camera; steering the player's Character waits for physics). World streaming runs in play mode
   through `StreamingModule`.
6. **The editor.** Panel by panel, each with its headless tests and its accessibility check.
7. **The player and export.** NativeAOT players for Windows, macOS and Linux; the web decision.
8. **Switch.** The C# editor becomes the release; the Rust tree stays for one release and is then
   removed, with `AGENTS.md`, `vision.md` and the docs rewritten for C#.

## Risks

- **The web player.** .NET in the browser runs on its WebAssembly build of the Mono runtime, with
  ahead-of-time compilation: downloads of several megabytes and slower code than Rust's `wasm32`
  build. Keeping it costs speed and size; dropping it drops a platform `vision.md` promises.
- **Silk.NET's WebGPU bindings** are updated only now and then; owning thin bindings is the fallback.
- **The native viewport inside Avalonia** limits what can be drawn over the scene view to what the
  WebGPU pass draws.
- **GC pauses** if anything in the play step allocates; the allocation test guards it.
- **The suite.** Fixes to craft-libs no longer reach Bayleaf, and a later return to the suite becomes
  a second port.
- **Two trees.** Until stage 8 every fix may be needed in both; stage 2 freezes features in Rust to
  keep that short.

## Questions for the operator

1. ~~Keep the web player?~~ Kept (2026-11-26).
2. ~~Keep sandboxed WebAssembly scripts?~~ No: C# scripts only (2026-11-26).
3. ~~Start stage 2?~~ Done, with stages 3 and most of 4 (2026-11-26); the operator stopped the work after stage 4.
4. The script host's choices of stage 4, under "Scripts" above: the consent per project folder, given by
   the person through `project.scripts.allow` (refused to agents) or `--allow-scripts`, with play running
   without the scripts until then; the watchdog's limit of 2 s per step; one assembly per project, so any
   change reloads every script; per-object scripts running in load order and then each script type that
   steps many; the play-mode module contract (`IPlayModule`) living in `Bayleaf.Scene`; the example
   scripts in `scripts/` at the root. Keep them?
