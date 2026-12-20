# Game interfaces

A game builds its menus and its display from files of its own: a **layout** (`.bui`) of nested
elements and **style** files (`.bstyle`) of rules that set their look. An **Interface** component
puts a layout over the game. The model and the layout engine are `crates/interface`; drawing and
input are `crates/ui-egui/src/game_interface.rs`, used by the editor's Game view and the player.

## Layout files (`.bui`)

```json
{
  "format": "bayleaf.interface",
  "version": 1,
  "styles": ["ui/menu.bstyle"],
  "root": {
    "kind": "panel",
    "name": "Screen",
    "style": { "width": "100%", "height": "100%", "alignItems": "center", "justify": "center", "gap": "16px" },
    "children": [
      { "kind": "text", "name": "Title", "text": "My Game", "style": { "fontSize": "40px" } },
      { "kind": "button", "name": "Start", "text": "Start", "classes": ["big"] },
      { "kind": "text", "name": "Score", "bind": "game:score" }
    ]
  }
}
```

Each element has a `kind` and may have:

| Field | What it is |
| --- | --- |
| `name` | How scripts and name rules find it: once per layout, at most 48 bytes, no `:` |
| `classes` | Class rules that apply to it (up to 16) |
| `text` | What text, a button, a toggle or a text field shows |
| `image` | An image file (PNG or JPEG), or a Camera Picture (`.bpicture`: what a camera draws, see `docs/automation.md`), relative to the project folder. A layout with an image showing a Camera Picture is written as version 7. On a world-space panel a Camera Picture shows black |
| `value` | A toggle's state (0 or 1), a slider's number, a progress bar's fill (0 to 1) |
| `min`, `max` | A slider's range (0 and 1 when left out) |
| `onClick` | The message the object's scripts get when the player clicks it, such as `openInventory`; any kind can have it (a panel, an image, a text), and it then answers the pointer and the keyboard as a button does |
| `bind` | Shows a game state value with no script: `game:<name>`, or `player:<name>` for the first player. Text and buttons show it as text; other kinds take it as their value. `text:<key>` shows a game text (below) instead of `text`, and `text:<key>#<value name>` a counted text whose form a game value's number picks |
| `style` | Its own style properties, applied last |
| `shown` | When an on-screen control shows: `touch` (on touch devices, the usual) or `always` (layout version 4) |
| `children` | The elements inside it; only panels, rows, columns and lists hold others |

Kinds: `panel` (a box, its children in a column unless its style says otherwise), `row`, `column`,
`text`, `image`, `button`, `toggle`, `slider`, `textField`, `list` (a column that cuts off entries
past its bottom and scrolls: under the mouse wheel while the game plays, or by its `value`, in points,
with a bar along its side), `progress`, `part` (below), and the on-screen controls `stick` and
`screenButton` (below).

## On-screen controls

For touch screens, a layout can hold a **Virtual Stick** (`stick`) and **On-Screen Buttons**
(`screenButton`, showing its `text`). They are written as layout version 4 (and a style picking
their kinds as style version 4). They show on touch devices (one a finger touched, or, in the web
player, a browser that says it has a touch screen), or always with `"shown": "always"`. A finger
that starts on one holds it, and the game does not get that finger for its own gestures; the mouse
holds it too, and with the keyboard focus (Tab, or the D-pad) the arrow keys lean a stick and Space
or Enter holds a button. A stick leans toward the finger, -1 to 1 each way (y up), fully at its
edge, with a still middle (0.15 of its reach). The Input Map reads them by name: `screen:Jump` is
held while the button (or stick) is held, `screen:Move/X+` (`X-`, `Y+`, `Y-`) how far a stick leans.
Agents hold them with `play.input` (`screen: {name: {x, y, pressed}}`). A stick reads in the
accessibility tree as a slider with its lean, a button as a button that is pressed or not.

## Parts

A layout can be used inside another as a **part**: an element `{"kind": "part", "name": "Character",
"layout": "ui/character.bui"}` shows that layout's root in its place, so a character menu made once
can go into the main display, twice if needed. The part takes the part element's name, and its own
classes and style come after the part layout's root's (the bigger layout sizes and places it); the
part's style files come along. Named elements inside it are called `<part>/<name>` (`Character/Health`),
so two uses never clash: scripts set `Character/Health` and hear `pressed:Character/Use`. Parts nest
up to 8 deep; one inside itself, a missing file, or a name grown past 56 bytes is an error, shown
over the game. Changing a part's file changes every layout that uses it. A part element's `texts`
(`{"Name": "Rogue"}`, layout version 2) gives named elements inside it other text where it is used,
by their names in the part (a name not in it is an error); the Interface panel shows a row for each.

In the Interface panel, **Save as Part** writes the picked element and what it holds to a layout
file of its own beside the layout (named after it) and puts a part using it in its place; **Open
Part** edits a picked part's layout. A row dragged in the tree goes before another, into it (its
middle, when it holds others) or after it; Up, Down, In and Out do the same from the keyboard.

A layout holds at most 4096 elements, nested at most 32 deep.

## Style files (`.bstyle`)

```json
{
  "format": "bayleaf.style",
  "version": 1,
  "rules": [
    { "kind": "button", "set": { "background": "#2d3440e6", "radius": "6px" } },
    { "class": "big", "set": { "fontSize": "28px", "padding": "12px 24px" } },
    { "name": "Start", "set": { "accent": "#ffb000" } }
  ]
}
```

A rule picks elements by exactly one thing: their `kind`, a `class` or their `name`. There are no
other selectors. The look of an element is worked out in one fixed order: its kind's defaults, then
kind rules, class rules and name rules (each in file order, the layout's style files in the order it
lists them), then its own `style`. Later wins.

## Properties

Every length has its unit written out: `px` (points, which the interface scales), `%` (of the
parent's inner size along the same axis) or `auto` (what the content needs). Shares (`grow`,
`shrink`, `opacity`) are plain numbers. Colours are `#rrggbb` or `#rrggbbaa`.

| Property | Values |
| --- | --- |
| `direction` | `row` or `column`: the way children are laid out |
| `gap` | a length in `px` between children |
| `padding` | one, two (top and bottom, then left and right) or four (top, right, bottom, left) lengths in `px` |
| `width`, `height`, `minWidth`, `minHeight`, `maxWidth`, `maxHeight` | `auto`, `px` or `%`; text wraps at the width its box ends up with, `minWidth` and `maxWidth` taken in, and the box is as tall as its lines are there |
| `grow` | how much of the room left over it takes, against its siblings (0 by default) |
| `shrink` | how much it gives up when there is too little room: 1 for text, which wraps; 0 for everything else, which keeps its size and runs past the box instead (a list's entries never shrink) |
| `alignItems` | `start`, `center`, `end` or `stretch`: where children sit across the direction |
| `alignSelf` | the same, for one element instead of its parent's `alignItems` |
| `justify` | `start`, `center`, `end` or `spaceBetween`: where children sit along the direction when they leave room |
| `background`, `color`, `borderColor`, `accent` | colours; `accent` is a control's own colour (a toggle's mark, a slider's and a progress bar's fill, the focus ring) |
| `borderWidth`, `radius` | lengths in `px` |
| `fontSize` | 4px to 400px |
| `textAlign` | `start`, `center` or `end` |
| `fontFamily` | `default` (the game's font, see [fonts](fonts.md)), or a font file of the project, like `fonts/Title.ttf` (layout and style version 5) |
| `fontWeight` | `normal`, `bold`, or 100 to 900: the file of the family beside it with the nearest weight (version 5) |
| `italic` | `true` or `false`: the italic file of the family beside it (version 5). A file that uses any of the three is written as version 5 |
| `visible` | `true` or `false`; a hidden element takes no room |
| `opacity` | 0 to 1 |
| `slices` | an image's borders in its own pixels, one, two or four as `padding` (layout and style version 3): the image is cut in nine, its corners drawn that many pixels wide (scaled with the layout) and its edges and middle stretched between them; borders wider than the box shrink alike. A file that uses it is written as version 3 |
| `mirrorInRtl` | `true` or `false` (the usual): an image that points one way (an arrow, a hand) is drawn as in a mirror while the game plays in a language read from right to left, as the interface around it is. A file that uses it is written as version 6 |
| `pointer` | `block` or `pass`: whether it takes the pointer, so a click on it does not also reach the game. By default controls, elements with `onClick` and boxes with a background take it; text, images and empty boxes let it through |
| `wrap` | `true` or `false` (the usual): a row or column whose children go on to the next line when one is full (version 8) |
| `columns` | a whole number from 0 (the usual: no grid) to 64: the box lays its children in a grid of that many columns, left to right and then down (version 8) |
| `lineGap` | a length in `px` between the lines of a wrapping box and between a grid's rows; `gap` when left out (version 8) |
| `position` | `flow` (the usual) or `overlay`: out of its parent's line, lying over the parent's inner box (version 8) |
| `anchor` | where an overlay sits in its parent's inner box: `topLeft` (the usual), `top`, `topRight`, `left`, `center`, `right`, `bottomLeft`, `bottom` or `bottomRight` (version 8) |
| `offset` | one or two lengths in `px`, across (right) then down, that move an overlay from its anchor; they may be below 0, and one sets both (version 8) |
| `layer` | a whole number from -100 to 100 (0 by default): the draw order among its siblings, higher over lower (version 8) |
| `aspectRatio` | `auto` (the usual), width over height: a number (`1`, `1.5`) or a share (`16/9`), from 0.01 to 100, or `image`: an image element's own picture's proportions (`auto` on other elements, and while the picture cannot be read) (version 8) |

A value is written as text in the files; a plain number or `true`/`false` (`"grow": 1`) reads as the
text it is written as, and is written back as text. A file that uses any property marked version 8
is written as layout (or style) version 8; older files still read.

Layout is flexible boxes, so a layout reads the same way every time: a box lays its children along
its direction with its gap, gives the room left over to those that grow (or takes it from those
that shrink), and places them across by `alignItems`.

- **Wrapping.** A row or column with `wrap: true` breaks its children into lines: a child that does
  not fit in what is left of a line starts the next one (one too long for any line has one of its
  own). Each line is laid out as a box of one line is, with its own grow, shrink and `justify`; the
  lines follow one another across, `lineGap` apart, each as thick as its thickest child (a single
  line is as thick as the box, as without wrapping). A list never wraps: it scrolls.
- **Grids.** A box with `columns` lays its children in a grid: every column is as wide as the
  others (the box's inner width less the gaps, shared out), each row as tall as its tallest child,
  `gap` between columns and `lineGap` between rows. A child's `alignSelf` (or the box's
  `alignItems`) places it in its cell both ways; with `stretch` (the usual) it fills its cell. `%`
  widths are of the cell. A grid that is not stretched and has no width of its own is as wide as
  its columns need (its widest child's width, once per column) when there is room for that. More children than fit make more rows, so twelve slots in four columns are three
  rows, and a fifth row comes with the seventeenth. A list with `columns` is a grid that scrolls
  down.
- **Overlays.** A child with `position: overlay` takes no room in its parent's flow: it lies over
  the parent's inner box (inside its padding), as big as its own size says (`%` of that box;
  `auto` is what its content needs), placed at its `anchor` and moved by its `offset`. It is cut
  off at the parent's edges, does not scroll with a list, and is drawn over the parent's other
  children, so a menu can lie over the display without hiding it.
- **Layers.** Siblings are drawn by `layer`, lowest first, and those drawn later take the pointer
  where they overlap; at the same layer, the children in the flow come first and then the
  overlays, each in the order the file lists them.
- **Aspect ratio.** An element with `aspectRatio` keeps its width over its height as its box
  changes: its width is worked out first (fixed, a share, stretched across a column or a grid
  cell, grown along a row, or its content) and its height follows, unless only its height is set,
  when its width follows the height. It does not stretch across a row, and does not grow down a
  column. `min`/`max` sizes still apply after it. `aspectRatio: image` takes the ratio from the
  image element's own picture, so a portrait given only a width keeps its shape whatever picture
  it shows.

For a language read from right to left every one of them is mirrored with the rest of the
interface: a grid starts on the right, a wrapping row's lines start on the right, and an overlay's
`left` anchors and offsets change sides.

## Editing a layout

Double-click a layout in the Project panel (or Edit in Interface Panel in the Inspector) to open it
in the **Interface** panel. On the left is the element tree: Add puts a new element into the picked
one when it holds others, else after it; Remove, Up, Down, Out (out of the element holding it) and
In (into the element above it) rearrange; Delete on a focused row removes it. In the middle the
layout shows as a game would at the chosen screen size, and a click picks the element under the
pointer. On the right are the picked element's fields and its own style: a field is written when
you leave it, Add Property lists every style property with a value to start from, and a value that
does not read is refused with the reason in the status bar. Between them, **Arrangement** sets how
a panel, row, column or list lays its children (**Children**: In One Line, Wrapping, or In a Grid
with its **Columns**) and whether an element lies in its parent's flow or over it (**Position**: In
the Flow or Over the Parent, with its **Anchor**); each writes the style properties above, which the
Style section shows too. Undo puts back the layout as it was before the last change. Every change
is a `ui.element.*` command, written at once.

## Editing a style file

Click a style file (`.bstyle`) in the Project panel to edit it in the Inspector: each rule in order,
what it picks elements by (a kind from the list, or a class or name typed) and its properties, with
Add Property, Up and Down (later rules win within their kind of rule), Remove Rule and Add Rule. A
value is written when its field is left; one that does not read is refused with the reason in the
status bar and stays to be fixed.

## The Interface component

`interface` has a `layout` (a `.bui` file), `visible`, and an `order`: interfaces with a higher order
draw over those with a lower one. The Game view shows interfaces while the game plays, and as a
preview before; the player draws them over the game.

The Game view's Size menu shows the game at an aspect ratio or a resolution of its own. At a
resolution the interface lays out on a screen that many points wide and high (a point a pixel, as
`scene.render` draws it), then shrinks or grows with the picture, so `%` lengths, wrapping and what
fits are as a player at that size sees them; the pointer and fingers reach its controls through the
same scaling. To check a size without a window, give `scene.render` its `width` and `height`.

## In the world

With `space: world` an Interface stands in the scene instead of over the screen: a flat panel at
its object, turned with it, `size` world units wide and high (`[2, 1]` by default), holding
`pointsPerUnit` interface points per world unit (200 by default; the picture is at most 2048 points
on a side). With `faceCamera` it always turns toward the camera, for a name tag or a health bar over
an enemy. The scene draws it like a sprite: hidden behind what stands in front of it, unlit, and
through the scene's post-processing, so its colours change with the tone mapping as the scene's do.
The Scene view shows it where it stands.

While the game plays, the pointer reaches the nearest panel it points at, through the scene, and
the panel's buttons, toggles, sliders and On Click elements answer as on the screen, with the same
messages to the scripts; a click on an element that takes the pointer is not also the game's.
On a touch screen the first finger drives the pointer, so it presses a panel as a click does, and
a finger that touches down where a panel's element takes the pointer is the panel's: the game does
not get it for its own touches and gestures. Something in the scene in front of a panel keeps the pointer from it. A press on a panel gives it the
keyboard and the gamepad (typing goes into its focused text field, the D-pad moves between its
controls) until a press lands elsewhere; so does a script's `ui_focus` or `play.ui.focus` moving
the focus to one of its elements (moving it to an element on the screen gives them back to the
screen). Commands and scripts treat a world interface as any other.
Not yet: a world panel's elements in the accessibility tree.

## While the game plays

The player moves the focus between buttons, toggles, sliders and text fields with Tab, presses with
the pointer, Space or Enter, and moves a focused slider with the arrow keys. With a gamepad, the
D-pad moves the focus to the nearest control that way (the first one when none has it) and the
bottom face button presses it; the game still reads the pad too. Each element is in the
accessibility tree with its role and its text. What the player does reaches the scripts of the
object that has the Interface:

- `pressed:<name>` when a button, or any named element with `onClick`, is pressed (value 0);
- the `onClick` message of the element clicked, as written (value 0), so several elements can
  share one handler: On Message or On Event (when it names an event a script declares; the Interface
  panel's On Click offers them) in a visual script, `Script::message` in Rust;
- `changed:<name>` when a toggle, slider or text field changes, with the new value (a text field's
  value is its length in characters);
- `focused:<name>` when the keyboard and gamepad focus moves to a named control (a button, toggle,
  slider, text field, on-screen control or element with `onClick`): by the player with Tab or the
  D-pad, by a script, or by `play.ui.focus` (value 0). So a selection can follow the
  D-pad, not only presses.

While the pointer is over an element that takes it, the game does not get its clicks: scripts read
no mouse button (`mouse_down`, actions bound to the mouse), and `pointer_over_interface` (Rust:
`pointer_over_interface()`; visual scripts: Pointer Position's Over the Interface) says so.

Scripts change an element's look with `ui_set_style` (one style property over what the files say,
such as `background` or `borderColor`; an empty value puts back what they say) and its classes with
`ui_class` (add one, take one off, or make one its only class), so a selected slot can be marked by
a class rule; and move the focus with `ui_focus` (the scripts then hear `focused:<name>` with the
next messages). In the Rust SDK, `Object::set_interface_style`, `add_interface_class`,
`remove_interface_class`, `set_interface_class` and `focus_interface`; in visual scripts **Set
Interface Style**, **Set Interface Class** (its Change: Add, Remove or Only This), **Focus Interface
Element** and **On Interface Focused**.
Scripts change elements with `ui_set_text`, `ui_set_value` and `ui_show`, and build the interface
while the game plays with `ui_add` (a new element of a kind, or a part from a layout file, into a
named element) and `ui_remove` (`docs/script-abi.md`); in the Rust SDK, `Object::set_interface_text`,
`set_interface_value`, `show_interface`, `add_interface_element` and `remove_interface_element`.
They read an element as it shows (what scripts and the player changed, bound values, what was
typed into a text field) with `ui_value` and `ui_text` (Rust: `Object::interface_value` and
`interface_text`; visual scripts: **Interface Value**, its Type Number or Text).
Visual scripts have the same in the Interface category: **On Interface Pressed**, **On Interface
Changed** (Value is the new value) and **On Interface Focused**, **Set Interface Value** (a number or, when its Type is Text, a text), **Show
Interface**, **Add Interface Element** (What is a kind or a `.bui` file; the new element is named by
the Name input, so a list of slots can be built in a loop) and **Remove Interface Element**.
Stopping play puts every interface back as its files say.

## Game text in the player's language

An element whose `bind` is `text:<key>` shows the game text of that key (from the project's text
tables, `.btext`, edited in the Game Text panel) in the language the game plays in, instead of its
own `text`; a key without text in that language shows the default language's, and an unknown key
shows the key. Placeholders in the text (`Score: {score}`) are filled from the game's state values
of that name (the game's, then the first player's), as `game:` binds show them. When a script, an
agent (`play.language.set`) or the player's earlier choice changes the language, every such element
follows at once. In the Interface panel, write `text:<key>` in the Bind field. Outside play the
element shows its own `text`, so write the default language's text there too.

A counted text (a key per plural form, `coins.one`, `coins.few`, `coins.other`) takes its count from
a game value: `text:<key>#<value name>`, such as `text:coins#coins`, shows the form the language
uses for the number of the game state value `coins` (the game's, then the first player's; rounded to
a whole number, and 0 while it is not set, as scripts read it) and fills `{count}` with it; other
placeholders are filled as above. It follows when the value or the language changes. The key is 1
to 128 bytes and the value name 1 to 64, with one `#` between them; a layout with another `text:`
form is refused when it is checked.

A panel, row, column or list whose `bind` is `language:menu` is the game's language menu: while
the game plays it holds a button for each of the project's languages, named in that language
(`Polski`, `Deutsch`; by its code where our table has no name), with the class `language` and, for
the language the game plays in, `chosen`, so styles can mark it. Each button is named and sends
`language:<code>`; pressing it plays in that language (kept for the next plays, as a script's
choice is), and the object's scripts hear the message too. The Interface panel's Add menu has
Language Menu, which adds such a column. Outside play it shows its own children.

### Languages read from right to left

While the game plays in a language read from right to left (Arabic, Hebrew, Persian, Urdu and the
others written in those scripts, or a code with such a script subtag, like `az-Arab`), its
interfaces are mirrored: each box is laid out as usual and then turned across the screen, so a row
starts on the right, a box's left padding is on its right and a list's scroll bar is on its left.
Text's `start` is the right edge and `end` the left; a toggle's box stands on the right of its
words; sliders and progress bars fill from the right, and the left arrow key raises a slider.
Pictures are not flipped, except those that point one way (an arrow, a hand) and say so with the
style property `mirrorInRtl: true`: they are drawn as in a mirror, a picture cut in nine with its
borders changing sides too. The text itself is shaped and ordered as the language reads (joined
Arabic letters, Latin words inside Hebrew left to right). The interface preview mirrors for the
project's default language. Such languages are offered in the language menu like any other.

## Commands

`ui.layout.get` and `ui.layout.set` (`{path, layout}`), `ui.style.get` and `ui.style.set`
(`{path, style}`) read and write the files, checking them first. Elements are addressed by their
place in the tree, child indices from the root (`[]` is the root, `[1, 0]` the first child of the
second): `ui.element.add` (`{path, into?, kind, index?}`), `ui.element.remove` (`{path, at}`),
`ui.element.move` (`{path, at, into, index}`) and `ui.element.set` (`{path, at, element}`, the fields
to change; `style` replaces the whole style) change one element, and write nothing when the result
would not read. `ui.element.saveAsPart` (`{path, at, to}`) writes an element to a layout file of its
own and puts a part in its place. While playing, `play.ui.state`
(`{id}`) gives an interface as it shows, `play.ui.press` (`{id, element}`) presses a button or flips a
toggle, and `play.ui.change` (`{id, element, value | text}`) moves a slider or types into a text
field, as the player would. `play.ui.focus` (`{id, element}`) moves the focus as the player would,
`play.ui.style` (`{id, element, property, value}`) and `play.ui.class` (`{id, element, class,
change: add | remove | only}`) change an element as a script would, and `play.ui.state` says which
element has the focus (`focused`) and each element's `classes` and own `style` as they are now.
`play.ui.text`, `play.ui.value`, `play.ui.show`, `play.ui.add` and `play.ui.remove` change it as a
script does (`docs/automation.md`). `asset.create` makes a layout (`interface`) or a style file
(`interfaceStyle`).

## Not yet

A picture that points a way (an arrow) is not flipped for a language read from right to left; a
style cannot yet choose a picture per direction.
