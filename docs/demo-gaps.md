# Engine gaps found while building the third-person demo

Written down while building a third-person 3D demo: what could not be done, or had to be worked
around, and how the engine should solve it. Each entry says what the code does now (checked against
the source on 2026-12-09), the demo's workaround, and the proposed fix with its tests.

Rules every fix follows:

- **The script ABI only grows.** A host function keeps its signature; new behaviour is a new import,
  listed in `docs/script-abi.md`, wrapped in the Rust SDK (`crates/script-sdk`) and, where it makes
  sense, given a visual script node (catalog and compiler in `crates/script/src/visual.rs`). Old
  modules that do not import it keep working.
- **What scripts read is as the step began; what they ask happens after the step**, like the
  existing `character_walk` and `velocity_of`.
- **Both physics worlds.** Character fixes go into `crates/physics/src/backend.rs` (3D) and
  `backend2d.rs` (2D) alike, with tests in both.
- **Editor and player alike.** Input fixes land in `crates/ui-egui/src/lib.rs` (`run_play_frame`)
  and `apps/bayleaf-player/src/lib.rs`, which both feed `Session::set_keys` and `set_pointer`.
- **Scene format changes** (a new component field) bump `doc::VERSION`.

## Summary

| # | Gap | Fix | Size or state |
|---|---|---|---|
| 1 | No pointer lock, no raw mouse motion | Pointer lock in play mode and the player; unclamped motion in the ABI | Done |
| 2 | Shift, Ctrl and Alt cannot be bound | Add the modifiers to the held keys | Done |
| 3 | Actions do not say pressed, held, released | `action_state` import: three bits, whatever the kind | Done |
| 4 | No mouse wheel | `mouse:WheelUp` / `WheelDown` bindings and a `wheel` import | Done |
| 5 | Scripts cannot read or set a character's vertical speed | A carried velocity in every direction: `character_velocity`, `character_set_velocity`, `character_push`; a gravity scale and fall limit | Done |
| 6 | A ceiling does not stop a rising character | Zero the upward speed when the move up was cut short | Done |
| 7 | Scripts do not know the project's gravity | `gravity` import | Done |
| 8 | Clips play at one speed only | `animation_speed` import; a ready walk/run mix | Medium |
| 9 | Blender tools missing in the agent session | Not an engine gap; keep the batch script | None |
| 10 | Character motion as scripts see it is uneven | Reproduce first; real velocity and wall contact in the ABI | Medium |

Suggested order: 2, 3, 4, 6, 7 (small, independent), then 1, 5, 10, 8.

## Input

### 1. No pointer lock and no raw mouse motion

**Now.** Scripts read the pointer over the game view (`pointer`, -1 to 1) and the mouse movement
bindings `mouse:MoveX+` and the like (`crates/script/src/actions.rs`). A movement binding reads
`moved / MOTION_FULL` clamped to 1, with `MOTION_FULL = 0.05`: a fast flick reads the same as a
slow one. The motion is 0 while the pointer is outside the view. Neither the editor nor the player
can hide or hold the cursor.

**Demo workaround.** The controller takes the difference of the pointer between steps (`mouseLook`:
always, while the right button is held, or never). It stops turning when the cursor reaches the
edge of the view.

**Fix.**

1. Pointer lock. A new host import `pointer_lock(on: i32) -> i32` asks for it after the step; the
   SDK wraps it as `set_pointer_lock(bool)`. While locked:
   - the player sends `egui::ViewportCommand::CursorGrab(CursorGrab::Locked)` (falling back to
     `Confined` where the platform has no lock) and `CursorVisible(false)`;
   - the editor does the same only while the Game view has focus;
   - Esc always releases it: in the editor before anything else sees the key, in the player as the
     first Esc. The game reads the lock as off from the next step.
   
   On the web the browser grants a lock only after a click, so the player asks on the next click on
   the canvas and the import reports `0` until then.
2. Raw motion. Read egui's `Event::MouseMoved(delta)` (device motion, which keeps coming while the
   cursor is held) into a new `Input::motion_raw: [f32; 2]` in points, summed over the frame. A new
   import `pointer_motion(out: i32) -> i32` writes the two numbers, unclamped, +Y up. It reports the
   motion while the pointer is over the view or locked, and returns `1` while locked.
3. The movement bindings keep their 0..1 meaning, since they are documented that way. Add
   `mouse:DeltaX` and `mouse:DeltaY` for a `value` action that reads the raw motion signed and
   unclamped, scaled so 1 is one point. This lets visual scripts look around without a new node.

**Done.** `pointer_lock`, `pointer_locked` and `pointer_motion`; the SDK's `set_pointer_lock`,
`pointer_locked` and `pointer_motion`; the `mouse:DeltaX` / `mouse:DeltaY` bindings; visual nodes
Lock Pointer and Mouse Motion. `bayleaf_ui_egui::pointer_lock` holds the pointer for the editor's
Game view (while it has the focus) and the player, and keeps the Esc that freed it from the game.
While locked, the movement bindings and Player Control follow the mouse's own motion. `play.input`
takes `motion` and `locked`, and `play.status` says `pointerLock`, so agents can do the same.

**Tests.**
- `actions.rs`: a delta binding reads beyond 1 and keeps its sign.
- `crates/script` host test: `pointer_motion` returns the motion while the pointer is outside the
  view if the pointer is locked.
- ui-egui kittest: `pointer_lock` from a script locks the pointer, Esc releases it and the game reads
  it as released, and focus stays reachable by keyboard.
- Player test: a locked pointer is released on Esc.

### 2. Shift, Ctrl and Alt cannot be bound

**Now.** Held keys come from `ctx.input(|i| i.keys_down)` in both apps. egui keeps the modifiers out
of `keys_down` (they are in `i.modifiers`), so `key:Shift` never reads as held.

**Demo workaround.** Sprint is on `E` (and the left stick press), walk on `C`.

**Fix.**
- Add `Shift`, `Ctrl` and `Alt` to the key set when `i.modifiers` has them, in a helper that both
  apps share. It lives in `bayleaf-engine` and takes plain booleans, so the engine does not depend
  on egui.
- On macOS, `Ctrl` is the Control key and `Cmd` is added as `Meta`.
- egui does not tell left from right, so `LeftShift`/`RightShift` would need winit's raw key events.
  Leave them out until a game needs them, and say so in `docs/script-abi.md`.
- In the editor, play mode must not take Ctrl with a letter away from editor shortcuts (Ctrl+S). The
  game still sees `Ctrl` held; editor shortcuts keep working as now.

**Done.** `bayleaf_ui_egui::held_keys` adds `Shift`, `Ctrl`, `Alt` and `Meta` for the editor and the player.

**Tests.**
- Host test: `key_down("Shift")` reads 1 when the input says Shift is held.
- `actions.rs`: `key:Shift` parses and reads.
- ui-egui kittest: holding Shift in play mode reaches the script.

### 3. Actions do not say pressed, held or released

**Now.** `action` returns one number by the action's kind: a trigger 1 in its step, held 1 while
down, value 0..1. The SDK's `action_held` is just `action > 0.5`. A trigger action cannot tell you
it is still held, and nothing tells the step it was let go.

**Demo workaround.** `Jump` is a `held` action and the script finds the press itself.

**Fix.**
- The host already keeps the previous step's values to make triggers; keep them for every action.
- New import `action_state(name_ptr, name_len) -> i32`, with bits: `1` held now, `2` went down this
  step, `4` came up this step. It works the same for every kind, a value action counting as held
  above 0.5.
- SDK: `action_pressed`, `action_released` and `action_down` (held, whatever the kind). `action_held`
  keeps its meaning.
- Visual scripts: the `On Action Pressed` node exists; add `On Action Released` and an `Action Held`
  value node.

**Done.** `action_state`, the SDK's `action_down`, `action_pressed` and `action_released`, and the visual node On Action Released. The Action node's Held output now reads the action as held while it is down, a trigger too.

**Tests.** `actions.rs` over three steps (down, held, up), for a trigger, a held and a value action,
checks each bit.

### 4. No mouse wheel

**Now.** No binding or import reads the wheel. egui has it (`raw_scroll_delta`, already used by
game interfaces in `crates/ui-egui/src/game_interface.rs`).

**Fix.**
- `Input::wheel: f32`: notches this step, +up. A pixel delta is divided by about 50 points a
  notch.
- Bindings `mouse:WheelUp` and `mouse:WheelDown` read 1 in a step with a notch, like a trigger.
- Import `wheel() -> f32` gives the signed amount for zooming.
- While the pointer is over an interface element that scrolls, the game reads 0, as the buttons do
  now (`pointer_over_interface`).

**Done.** `play.input` takes `wheel` too, and each step takes what was turned since the one before.

**Tests.**
- `actions.rs`: the wheel bindings parse and read.
- Host test: the wheel reads 0 over an interface that takes the pointer.

## Character physics

### 5. Scripts cannot read or set a character's vertical speed

**Now.** `Walker { walk, vertical, grounded }` in `backend.rs`. `walk_characters` adds gravity to
`vertical` each fixed step. `jump` sets `vertical`, but only when grounded. Scripts can set `walk`
(`character_walk`, whose Y adds to the move) and `jump`, and read `grounded`. They cannot read or
set `vertical`.

**Demo workaround.** The script keeps its own copy of the vertical speed (`physics_up`, with the
project's gravity typed in by hand) and adds its own through `character_walk`'s Y. That is an
estimate, and it drifts whenever script steps and physics steps do not line up.

**Fix.**
- `Physics::vertical(id) -> Option<f32>` and `set_vertical(id, speed)`, in both backends.
- Imports:
  - `character_vertical(handle) -> f32`: as the step began;
  - `character_set_vertical(handle, speed: f32) -> i32`: after the step, in the air or not.
  
  With these a script writes coyote time, air jumps, short jumps (cut the speed on release), faster
  falling and a terminal speed itself. `character_jump` keeps its meaning: a jump from the ground.
- `CharacterBody.gravity_scale` (default 1, serde default, skipped when 1; bumps `doc::VERSION`).
  It is applied in `walk_characters` as `gravity.y * scale`. The Inspector shows it under the Character.
- Optional: `CharacterBody.max_fall_speed` (0 means none), clamping `vertical` from below. It is
  cheap and saves every game from writing it.

**Done, wider than planned.** Not only the vertical speed: a character carries a velocity in every
direction from step to step (jumps, gravity, pushes; its walking stays apart), and scripts read it
(`character_velocity`), set it (`character_set_velocity`) and add to it (`character_push`, so
knock-backs from several scripts add up). Gravity adds to it along the world's gravity, X and Z
included, times the Character's `gravityScale`, and `maxFallSpeed` caps the fall along gravity.
Along each axis where something stops the move (a ceiling, a wall, the ground) the carried speed that
way ends, which also covers gap 6. Carried speed across the ground is kept until something stops it
or a script changes it. A 2D Character carries X and Y. Visual scripts have Character Velocity, Set
Character Velocity, Push Character and Gravity. Scene format 49.

**Tests.** In both worlds:
- `set_vertical` in the air changes the height reached;
- `gravity_scale` 2 makes a fall take about 1/√2 as long (a relation, not a number);
- `vertical` reads back what physics holds;
- the hostile-params test gets the new imports' bad handles and non-finite speeds.

### 6. A ceiling does not stop a rising character

**Now.** `walk_characters` zeroes `vertical` only when grounded and falling. Hitting a ceiling while
rising leaves `vertical` positive until gravity uses it up, so the character hangs under the
ceiling.

**Demo workaround.** The script notices it should be rising but stands still, and stops rising.

**Fix.**
- In `walk_characters` (both backends), after `move_shape`: if `walker.vertical > 0` and the move
  went up by less than half of what was asked (`moved.translation.y < 0.5 * desired.y`), set
  `vertical = 0`.
- Count only the vertical part. Autostep and slopes can lift a character more than asked, never
  less, so the check does not fire on stairs.
- Better still: use the controller's collision callback (the `|_| {}` passed to `move_shape`
  today) and zero `vertical` when a collision's normal points down (`normal.y < -0.5`). That names
  the cause instead of guessing from the distance.

**Done** with the distance check (`after_ceiling` in `crates/physics/src/lib.rs`); the collision callback is left for when character contacts are reported (gap 10).

**Test.** In both worlds, a character jumping under a low ceiling starts falling within a few steps
of touching it, and lands much sooner than the same jump with no ceiling.

### 7. Scripts do not know the project's gravity

**Now.** The gravity is in Project Settings (`gravity: [f32; 3]`, `crates/engine/src/project_cmds.rs`)
and in the physics world. No import reads it.

**Fix.**
- Import `gravity(out: i32) -> i32` writes the three numbers the physics world uses (the project's
  setting in play mode), and returns `0` (writing zeros) when the physics module is off.
- SDK: `gravity() -> [f32; 3]`. Visual scripts: a `Gravity` value node.

**Done**; the visual node Gravity came with gap 5.

**Test.** Host test: the import reads what Project Settings set, and a changed setting shows from the
next play start.

## Animation

### 8. Clips play at one speed only

**Now.** `animation_play` plays a clip at its own speed. Animation states already have:
- a Clip node with a `speed` setting (0 to 10, `crates/animation/src/states.rs`);
- a Mix node that blends A and B by a parameter (walk and run by speed).

So the tools exist, but they need a states file, there is no ready one, and a Clip's speed is fixed.

**Demo workaround.** The clips are made for the controller's default speeds (walk 2, run 5, sprint
7.5).

**Fix.**
1. Import `animation_speed(handle, speed: f32) -> i32`. It sets the playback rate of what
   `animation_play` started, after the step, from 0 to 10. It is not part of `animation_play`,
   whose signature stays. A script calls it every step with `speed / clip_speed`, so the feet keep
   up without restarting the clip. SDK: `Object::set_clip_speed`.
2. In animation states, let a Clip's speed come from a number parameter: a `speedBy` setting naming
   the parameter, times the fixed speed. A walk/run Mix then also plays at the right rate.
3. A ready example: `locomotion.banim` beside the third-person preset or sample, with Idle →
   Mix(Walk, Run by `speed`) and a Jump state. Its parameter is set with `animation_number("speed")`.

**Tests.**
- `crates/animation`: a clip at speed 2 reaches a pose at half the time.
- A Clip with `speedBy` follows its parameter.
- The every-node tests list the new setting.

## Tools

### 9. Blender tools were missing in the agent session

Not an engine gap: the session that built the demo had no Blender MCP server configured. The
model was made with Blender in batch mode (`blender -b --python tools/make_character.py`). That is
the better record: the script rebuilds the model.

**To do.**
- Keep the script with the demo.
- Record the model and the script in `ATTRIBUTION.md` (own work, made by the script).
- Configure an MCP server only in the agent's own settings, never committed (`.claude/` stays out
  of the repository).

## Observations

### 10. Character motion as scripts see it is uneven

**Now.** Physics steps at a fixed 1/60 s (`STEP`, `crates/physics/src/lib.rs`), keeping the
leftover time in `pending` (at most `MAX_STEPS_PER_FRAME` steps a frame). Shown places are already
smoothed: `shown()` blends each dynamic body and character between its place a step before and now,
by how far the game's time is behind the world's. The scene gets the blended place, so a picture
should not jerk. The order of a play step (`crates/engine/src/play.rs`) is: scripts, then
animation, then physics. So scripts read the place physics showed at the end of the last step.

The demo still saw steps with no movement followed by double ones. That points at something the
smoothing misses:
- a frame where the character was moved by hand (`before` is cleared on teleport and on
  re-placing);
- or `ahead` running past one step when a frame takes several steps.

`velocity_of` on a character reads the capsule's rigid-body velocity as the step began. For a
position-driven kinematic body that is what the last step moved it by. It is neither the walk asked
for nor whether a wall stopped it.

**Demo workaround.** The controller decides it has hit a wall only after three steps in a row
without moving.

**Fix.**
1. Reproduce first. Write a physics test that steps a walking character with uneven frame times
   (0.010, 0.023, 0.016, …) and checks that the shown place moves forward every frame and never jumps
   by more than about twice the average. If it fails, fix `shown()` or where `before` is set. If it
   passes, look at the demo's frame times next.
2. Real motion for scripts. New import `character_motion(handle, out: i32) -> i32` writes seven
   numbers, as the step began:
   - the velocity the last fixed step actually moved the character at (three numbers);
   - the normal of the wall it was stopped by, or zeros (three numbers);
   - a flag set when the walk asked for was cut by more than half.
   
   The controller's collision callback gives the normals. A script then knows "I hit a wall" in one
   step, without guessing from positions.

**Tests.**
- The uneven-steps test above.
- A character walking into a wall reports the wall's normal and the blocked flag in the step after
  contact, in both worlds.
