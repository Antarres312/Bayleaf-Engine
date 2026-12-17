# Version control

Scenes (`.bscene`) and prefabs (`.bprefab`) are text files written so that two people's changes to
them merge, with a version control tool's ordinary line merge and better still with Bayleaf's own
merge driver, which merges by object, component and field. A file a merge could not decide
everywhere still opens in the editor, which shows each conflict and lets you keep one side.

## How the files are written

Since scene format 82 (`crates/scene/src/doc.rs`, `doc::file_text`):

- Objects are listed by id, not in hierarchy order. Each object names its `parent` (left out at the
  top of the scene) and its place among its parent's children (`order`, left out when 0). Objects two
  people add land in different places of the file instead of both at its end.
- Keys come in a fixed order: `id`, `parent`, `order`, `components` first in an object, the rest by
  name. Nothing in the file changes on its own, so saving an unchanged scene writes the same bytes.
- Short lists of numbers (positions, rotations, colours, tile cells) are written on one line; longer
  lists one item a line, so a change touches only the lines of what changed.
- Older files still open and are written in this form when saved.

Prefabs are written the same way. A prefab variant keeps its changes on its base (`changes`) rather
than objects, and its lists are written as before.

With a plain line merge, changes to different objects, and to different components of one object,
merge without conflicts, and so do objects added on both sides unless their ids happen to sort next
to each other. Changes on both sides to one value, an object deleted on one side and changed on the
other, and objects added next to each other in id order are line conflicts. The merge driver below
decides all but the first two by itself.

## The merge driver

`bayleaf-cli merge <base> <ours> <theirs>` merges three versions of a file and writes the result over
ours, as a version control tool expects of a merge driver. It exits with 0 when it merged cleanly and
with 1 when conflicts are left in the file. To use it in a git repository, add to the project's
`.gitattributes`:

```
*.bscene merge=bayleaf
*.bprefab merge=bayleaf
```

and name the driver in the repository's settings:

```
git config merge.bayleaf.name "Bayleaf scene merge"
git config merge.bayleaf.driver '"C:/path/to/bayleaf-cli.exe" merge %O %A %B'
```

The editor does both: **File > Set Up Scene Merging** (`merge.setup`) adds the lines the project's
`.gitattributes` lacks and writes the settings with `git config`, naming the `bayleaf-cli` beside
the editor (or the one its `cli` param names). When git cannot be run or the project is not in a
repository it writes only `.gitattributes`, and says so with the lines to run. Each person sets the
driver up in their own clone, as git keeps these settings out of the repository.

A file the driver cannot merge by object (a prefab variant, a file that does not read) is merged by
line with `git merge-file` instead, which marks its conflicts in the text.

### How it decides

Objects are matched by id; an object's parent and each field of its components are merged on their
own (`crates/scene/src/merge.rs`). Against the base, the version both sides started from:

- A value changed on one side takes that side's; changed alike on both, it is kept. A set of fields
  is merged field by field, a list of things (scripts, layers) item by item when no side added or
  removed items; a list of numbers (a position, a colour) is one value.
- A value changed differently on both sides is a conflict.
- An object added on one side is added; one deleted on one side and not changed on the other is
  deleted. One deleted on one side and changed on the other, or given new objects inside it, is a
  conflict about the whole object (with what is inside it).
- The order of a parent's children follows the side that reordered them; what the other side added
  goes after the object it follows there.
- Moves on both sides that would put objects inside each other keep ours, and are a conflict.
- The scene's settings merge field by field too.

Values are compared as this engine writes them (each version is read and written again first), so a
file written by an older version merges with one written now.

## Mending a conflicted file

A file with conflicts holds our side of each (ours is the version merged into: the branch checked
out) and lists every conflict under `conflicts`: the object (none for the scene's settings), the
path to the value (`parent`, or `components`, a component and its fields), and the base's, our and
their value, each left out where that side has none. For a whole object each side's value is the
list of objects it keeps. The file does not open as a scene until the conflicts are mended.

Opening it in the editor (from the Project panel, File > Open Scene… or File > Mend Merge
Conflicts…) shows the Mend Merge Conflicts window instead: each conflict with where it is, the base
and both sides, and Keep Ours and Keep Theirs; Keep Ours for All and Keep Theirs for All choose for
every one. Once none are left the file is a plain scene or prefab again, and Open opens it.

A file with a line merge's own conflict markers (merged without the driver) is read too: its two
sides are merged by object first. Without the base in the markers every difference inside them is a
conflict, so set `git config merge.conflictStyle zdiff3` (or `diff3`) to keep the base there.

Agents and scripts do the same with commands (`docs/automation.md`):

- `merge.files {ours, theirs, base?, output?}` merges three versions.
- `merge.conflicts {path}` lists a file's conflicts, numbered, with where each is in words.
- `merge.resolve {path, pick, conflicts?}` keeps `ours` or `theirs` for the conflicts named (all
  when left out). A choice that would leave the file unreadable is refused and nothing is written.

All of them read and write files only inside the automation roots.

## Not covered yet

Materials and visual scripts (graph files) merge by line only: their nodes are numbered in order,
so nodes two people add take the same numbers, and merging them by node needs ids that do not meet
first. Prefab variants merge by line too.
