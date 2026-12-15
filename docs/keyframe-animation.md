# Keyframe animation

A keyframe animation (`.btimeline`, `crates/scene/src/timeline.rs`) is made for one prefab. It names
the prefab, has a length in seconds, plays once or loops, and lists the parts that take part: objects
of the prefab's hierarchy, by their ids in the prefab file. Each part has tracks, one value each:

- `{"component": "transform", "field": "position"}` (or `rotation`, `scale`), or any other
  component's field (`{"component": "pointLight", "field": "color"}`; a field inside an object field
  is named with dots);
- `{"script": "scripts/flicker.wasm", "property": "rate"}`: a property of the part's script with that
  module.

A track's keys are in time order. Each holds a value (a number, up to 16 numbers, true/false or text)
and says how it eases to the next key: `step` holds the value until the next key, `linear` goes evenly,
`smooth` (the default) starts and ends gently, and `curve` follows the key's own `curve`, two handles
`[x1, y1, x2, y2]` of a cubic curve from (0, 0) to (1, 1): the x values are fractions of the time to the
next key (0 to 1), the y values fractions of the way to its value (from -2 to 3, so a curve may
overshoot). Numbers and lists of numbers of the same length blend;
anything else holds until the next key. Before the first key a track has the first key's value, after
the last the last key's. `frameRate` (1 to 240, 30 when a version 1 file leaves it out) is the step the
editor snaps keys to.

```json
{
  "format": "bayleaf.timeline",
  "version": 4,
  "prefab": "props/lamp.bprefab",
  "length": 2.0,
  "looping": true,
  "frameRate": 30,
  "parts": [
    { "id": "<32 hex digits>", "tracks": [
      { "target": { "component": "transform", "field": "position" },
        "keys": [ { "time": 0.0, "value": [0, 0, 0], "ease": "linear" },
                  { "time": 2.0, "value": [0, 1, 0], "ease": "smooth" } ] } ] }
  ]
}
```

## Which objects are the parts

Opening a prefab on its own (`prefab.open`) keeps its file's object ids, so there the parts are the
objects themselves. A placed copy holds the file's objects in the same hierarchy order, so a part is
found at its place in that order (`Binding::by_order`). Objects inside a copy of another prefab nested
in this one get new ids each time that copy updates from its file, so they cannot take part.

## Playing a timeline from other code

The interface is three calls, so animation states can drive timelines like any other clip:

- `Timeline::local_time(seconds)`: the moment a clock shows, wrapped when the timeline loops and
  held at the end when it plays once (`Timeline::finished` says when that is);
- `Timeline::sample(time)`: every track's value at that moment, as `Sample { part, target, value }`;
- `timeline::apply(scene, &binding, &samples)`: writes them to the objects a `Binding` names, each
  component once, and returns what could not be set.

Blending two timelines is blending their samples (`timeline::blend`) before `apply`.

## Editing

Every edit is a `timeline.*` command and one undo step (`engine.commands` lists their params):
`timeline.new`, `open`, `save`, `close`, `get`, `set` (length, looping, frame rate), `part.add`,
`part.remove`, `track.add`, `track.remove`, `key.set` (with `curve` for a curve ease), `key.move`
(by some seconds, or stretched by `scale` from `pivot`), `key.remove`, `key.copy`, `key.paste`.

`timeline.seek` moves the playhead and shows the prefab's pose there, without play mode: the pose is
never an undo step and never dirties the prefab or the scene, and the values it replaced come back
before any other command runs (`timeline.pose.end` puts them back at once). With `timeline.record`
on, `scene.component.set` and `scene.script.setProperty` on a posed part become `timeline.key.record`:
the changed values are keyed at the playhead instead of changing the prefab. That is how the scene
view's handles and the Inspector place keys while recording.

The editor's Keyframes panel shows the tracks under a time ruler; its keyboard use is described at the
top of `crates/ui-egui/src/timeline_view.rs`.

## In play mode

A Keyframe Animation component (`keyframeAnimation`: `animation`, `playOnStart`, `speed`) on the
prefab copy's root plays the file on that copy. `timeline.play {id}` and `timeline.stop {id}`, the
`timeline_play` and `timeline_stop` host functions (Rust: `Object::play_keyframes`,
`Object::stop_keyframes`) and the Play and Stop Keyframe Animation nodes start it from the beginning
and stop it where it is.

## Cutscenes

A cutscene is a timeline (version 3 and on) made for a whole scene rather than a prefab: it has no `prefab`,
its parts are the scene's own objects by their ids, and it has a `cutscene` with tracks of its own.

- `cuts`: camera cuts, `{time, camera, blend}`. From its moment the game shows what `camera` (a scene
  object with a Camera) sees; with `blend` seconds it goes over from the camera of the cut before
  (position, turn, field of view). Before the first cut the scene's own camera shows; the first cut
  has nothing to blend from.
- `sounds`: named tracks of `{time, sound, volume}`: a sound file played once, heard the same
  everywhere, as the Cutscene Player object's sound. A track with `at: {object, range}` (version 4)
  plays its sounds from that scene object's place in the world, following it as it moves, heard up
  to `range` world units away (30 when left out), through the listener as other placed sounds are;
  its sounds do not play while the object is gone.
- `post` (version 4): post-processing tracks `{value, keys}`, one per `value` of `exposure`,
  `bloom`, `contrast`, `saturation` and `vignette`, with keys like a property track's. Each keyed
  value goes over the scene's own and its areas' while the cutscene shows, as far as the project's
  graphics allow the effect; it is never saved with the scene.
- `events`: named tracks of `{time, target?, message, value}` or `{time, target?, function, value}`:
  the message sent to the scripts of `target` (every object's when left out), or a visual script's
  function called (the message `call:<function>`).
- A part's `active`: `{time, on}` keys: from each the object and what is under it are drawn or not.
  Its scripts, physics and sounds go on; only drawing stops.
- A part's `clips`: `{time, clip, fade, looping}` or `{time, state, fade}` keys: the part's Animator
  plays the clip, or goes to the animation state.
- A part's `lights` (version 4): tracks `{value, keys}` of `color` (three numbers 0 to 1),
  `intensity` or `range` (a 2D Light's radius; a Directional Light has none), keyed and eased like a
  property track, on whichever light the object has (Point, Spot, Directional or 2D).

A part's property tracks are those of any timeline, so a cutscene moves objects, turns cameras, and
changes the `start` of a Follow Spline (a camera on a path: keyed with speed 0 it is placed along the
spline; a new start puts it there) or the target and framing of a Frame Target. The Frame Target
component (`frameTarget`: `target` by name, `offset`, `framing`, `damping`) turns its object so that
the target, raised by `offset`, shows at `framing` on the picture (-1 to 1 across and up, 0 the
middle), catching up over `damping` seconds in play.

### Playing a cutscene

A Cutscene Player component (`cutscenePlayer`: `cutscene`, `playOnStart`, `end`, `speed`,
`skippable`, `skipAction`) plays the file over the scene. At its end it stops (`once`, the scene's
own camera shows again), starts over (`loop`) or keeps its last moment on show (`hold`). Its
object's scripts hear `cutsceneStarted` when it starts and `cutsceneFinished` when it ends (the
value 1 when it was skipped; a stop is not an end). A skippable one is skipped by the input action
`skipAction` (as the object's scripts read input) or `cutscene.skip`.

Played through, each key of a sound, event or clip track happens once, as the playhead passes it;
a loop passes them again each time round. Moved forward (`cutscene.seek`, a skip), a cutscene sends
the messages and starts the clips it passes over, in order, so the game is where it would be, and
plays none of the sounds; a skip also stops the sounds it started. Moved back, it sends nothing.
Its parts stay where it left them when it stops, and come back as they were when play stops.

`cutscene.play`, `stop`, `pause` (`{id, paused?}`), `seek` (`{id, time}`), `skip` and `status`
control it in play mode; scripts use the `cutscene_*` host functions (`docs/script-abi.md`; Rust:
`Object::play_cutscene` and the others) and the Play, Stop, Pause and Move Cutscene To nodes and
Cutscene Playing.

### Editing a cutscene

`timeline.new {cutscene: true, length?, path?}` starts one for the open scene. The `timeline.*`
commands edit its parts' tracks; `cutscene.track.add` (`{kind: sound | event, name}`, `{kind: post,
value}`, `{kind: active | clips, part}` or `{kind: light, part, value}`), `cutscene.track.set`
(`{track, name?, at?, range?}`: a track's name, a sound track's place), `cutscene.track.remove`,
`cutscene.key.set`, `cutscene.key.remove` and `cutscene.key.move` its scene tracks, each one undo
step. A track is named `{kind: "cuts"}`, `{kind: "sound" | "event", index}`, `{kind: "post",
value}`, `{kind: "active" | "clips", part}` or `{kind: "light", part, value}`. The playhead
(`timeline.seek`) also shows the cut's camera, hides what is off and turns Frame Targets and Follow
Spline objects, and `scene.render` right after it draws that camera's picture; the editor's playhead
sends no messages and plays no sounds. It also sets the light and post-processing tracks' values,
putting the lights back as they were when the pose ends.

In the editor, the Keyframes panel's Add Cutscene Track adds a Post-processing Track of a value, and
a Light Track for a selected object with a light; a sound key's settings choose where the track is
Heard From (Everywhere, or an object) and its Range. The Scene view's Cut Camera, shown while a
cutscene is open, looks through the camera the cutscene cuts to at the playhead, with that camera's
post-processing, so the shot is seen as the game will show it while it is keyed.
