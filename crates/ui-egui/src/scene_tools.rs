//! The Scene view's tool palette: tool buttons on an edge of the view, a column on the sides and
//! a row on the top and bottom, dragged by its grip to any place on any edge.
//!
//! Move, Rotate, Scale and Bounds are always there; tools for what the selected object has join them:
//! Edit Collider for a Collider or Collider 2D, Paint, Erase and Pick Tile for a Tile Map, Sculpt
//! Terrain and Paint Terrain for a Terrain, and Paint Scatter for a Scatter. The project's plugins
//! add tools of their own after them ([`crate::plugin_parts`]).
//! Each tool also has a key while the view has focus, and the Inspector edits the same values by
//! keyboard. Edit Collider puts grips on the collider's sides (and a polygon's corners); dragging
//! one changes the collider through `scene.component.set`, as one undo step per drag.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, Vec3};
use bayleaf_engine::scene::components::{Collider, Collider2d, ColliderShape, ColliderShape2d, SceneComponent, TileMap};
use bayleaf_engine::scene::terrain::{Scatter, Terrain};
use egui::{Pos2, Rect, Stroke, pos2, vec2};

use crate::Editor;
use crate::gizmo::{self, Projector};
use crate::i18n::{tf, tl};
use crate::personalization::{Edge, PalettePlace};
use crate::scene_view::SceneView;
use crate::theme;

/// A tool of the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    /// Dragging the selected object's handles moves, turns or resizes it.
    Handles(gizmo::Tool),
    /// Grips on the selected object's bounds size it from the other side; its inside moves it.
    Bounds,
    /// Grips on the selected object's collider resize it and move its sides.
    Collider,
    /// Dragging over the selected Tile Map in the 2D view paints the brush's tile.
    Paint,
    /// Dragging empties cells.
    Erase,
    /// A click on a cell makes its tile the brush's.
    PickTile,
    /// Dragging over the selected Terrain raises, lowers, smooths or flattens its ground.
    SculptTerrain,
    /// Dragging over the selected Terrain paints one of its material layers.
    PaintTerrain,
    /// Dragging over the selected Scatter's ground places its things.
    PaintScatter,
    /// Grips on the selected Spline's points and handles move them; clicks choose, add and remove points.
    Spline,
    /// A plugin's tool, by its place among those offered now ([`crate::plugin_parts::offered_tools`]).
    Plugin(u16),
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Tool::Handles(gizmo::Tool::Move) => "Move Tool",
            Tool::Handles(gizmo::Tool::Rotate) => "Rotate Tool",
            Tool::Handles(gizmo::Tool::Scale) => "Scale Tool",
            Tool::Bounds => "Bounds Tool",
            Tool::Collider => "Edit Collider",
            Tool::Paint => "Paint Tiles",
            Tool::Erase => "Erase Tiles",
            Tool::PickTile => "Pick Tile",
            Tool::SculptTerrain => "Sculpt Terrain",
            Tool::PaintTerrain => "Paint Terrain",
            Tool::PaintScatter => "Paint Scatter",
            Tool::Spline => "Edit Spline",
            // A plugin's tool has its own label, as the plugin gives it.
            Tool::Plugin(_) => "",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Tool::Handles(gizmo::Tool::Move) => "Drag the handles on the selected object to move it",
            Tool::Handles(gizmo::Tool::Rotate) => "Drag the rings on the selected object to turn it",
            Tool::Handles(gizmo::Tool::Scale) => "Drag the handles on the selected object to resize it",
            Tool::Bounds => {
                "Drag an edge or corner of the selected object to size it from the other side (Shift keeps proportions, Alt sizes from the centre); drag inside to move it"
            }
            Tool::Collider => "Drag the grips on the collider's sides to resize it; Ctrl goes in tenths",
            Tool::Paint => "In the 2D view, drag over the tile map to paint the chosen tile; right-drag erases",
            Tool::Erase => "In the 2D view, drag over the tile map to empty its cells",
            Tool::PickTile => "Click a cell of the tile map to paint with its tile",
            Tool::SculptTerrain => "Drag over the terrain to shape its ground as the Terrain card says; the right button the other way",
            Tool::PaintTerrain => "Drag over the terrain to paint the layer the Terrain card picks",
            Tool::PaintScatter => "Drag over the ground to place the Scatter card's layer; the right button takes them away",
            Tool::Spline => {
                "Drag a point or a handle to move it (Alt: a handle alone); click a point to choose it, Ctrl+click to add one after it, Alt+click a point to remove it. Keys: [ and ] choose, Insert adds, Backspace removes"
            }
            Tool::Plugin(_) => "",
        }
    }

    /// The key that picks the tool while the scene view has focus; a plugin's tools have none, so
    /// they never take one of the editor's.
    pub fn key(self) -> Option<egui::Key> {
        Some(match self {
            Tool::Handles(tool) => tool.key(),
            Tool::Bounds => egui::Key::T,
            Tool::Collider => egui::Key::C,
            Tool::Paint => egui::Key::B,
            Tool::Erase => egui::Key::X,
            Tool::PickTile => egui::Key::I,
            Tool::SculptTerrain => egui::Key::H,
            Tool::PaintTerrain => egui::Key::P,
            Tool::PaintScatter => egui::Key::K,
            Tool::Spline => egui::Key::N,
            Tool::Plugin(_) => return None,
        })
    }
}

/// A picture on the palette: a tool's own, or one of the others a plugin's tool may name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Tool(Tool),
    /// A brush's round tip on a stroke.
    Brush,
    /// A marker standing on the ground.
    Place,
    /// A ring with an arrow round it.
    Spin,
}

impl Icon {
    /// The picture a plugin's tool names (`bayleaf_engine::plugins::editor_parts::ICONS`).
    pub(crate) fn named(name: &str) -> Option<Icon> {
        Some(match name {
            "move" => Icon::Tool(Tool::Handles(gizmo::Tool::Move)),
            "rotate" => Icon::Tool(Tool::Handles(gizmo::Tool::Rotate)),
            "scale" => Icon::Tool(Tool::Handles(gizmo::Tool::Scale)),
            "bounds" => Icon::Tool(Tool::Bounds),
            "collider" => Icon::Tool(Tool::Collider),
            "paint" => Icon::Tool(Tool::Paint),
            "erase" => Icon::Tool(Tool::Erase),
            "pick" => Icon::Tool(Tool::PickTile),
            "sculpt" => Icon::Tool(Tool::SculptTerrain),
            "paintGround" => Icon::Tool(Tool::PaintTerrain),
            "spline" => Icon::Tool(Tool::Spline),
            "scatter" => Icon::Tool(Tool::PaintScatter),
            "brush" => Icon::Brush,
            "place" => Icon::Place,
            "spin" => Icon::Spin,
            _ => return None,
        })
    }
}

/// The selected object's collider, 3D or 2D.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shape {
    Three(Collider),
    Two(Collider2d),
}

impl Shape {
    fn of(editor: &Editor, id: StableId) -> Option<Self> {
        let scene = editor.session.scene();
        scene.get::<Collider2d>(id).cloned().map(Shape::Two).or_else(|| scene.get::<Collider>(id).cloned().map(Shape::Three))
    }

    fn component(&self) -> &'static str {
        match self {
            Shape::Three(_) => Collider::NAME,
            Shape::Two(_) => Collider2d::NAME,
        }
    }

    fn value(&self) -> serde_json::Value {
        match self {
            Shape::Three(c) => serde_json::to_value(c),
            Shape::Two(c) => serde_json::to_value(c),
        }
        .unwrap_or_default()
    }
}

/// A grip on a collider: on the side along `axis` that `sign` faces, or on a polygon's corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grip {
    pub axis: usize,
    pub sign: f32,
    pub corner: Option<usize>,
    /// Where it is, in the object's own space before its scale.
    pub at: Vec3,
}

/// The grips of a collider.
pub(crate) fn grips(shape: &Shape) -> Vec<Grip> {
    let sides = |center: Vec3, half: Vec3, axes: usize| {
        (0..axes)
            .flat_map(|axis| [1.0, -1.0].map(|sign| Grip { axis, sign, corner: None, at: center + Vec3::AXES[axis] * half[axis] * sign }))
            .collect::<Vec<_>>()
    };
    match shape {
        Shape::Three(c) => {
            let center = Vec3::from(c.offset);
            let half = match c.shape {
                ColliderShape::Box => Vec3::from(c.size) * 0.5,
                ColliderShape::Sphere => Vec3::splat(c.size[0] * 0.5),
                ColliderShape::Capsule => Vec3::new(c.size[0], c.size[1], c.size[0]) * 0.5,
                // A model's shape is sized by the model, not by dragging.
                // A plane's sides along its two axes; none along the axis it faces.
                ColliderShape::Plane => {
                    let normal = c.plane.normal();
                    return sides(center, Vec3::from(c.extent()) * 0.5, 3).into_iter().filter(|g| g.axis != normal).collect();
                }
                ColliderShape::Mesh | ColliderShape::Convex => return Vec::new(),
            };
            sides(center, half, 3)
        }
        Shape::Two(c) => {
            let center = Vec3::new(c.offset[0], c.offset[1], 0.0);
            match c.shape {
                ColliderShape2d::Polygon => {
                    c.points.iter().enumerate().map(|(i, p)| Grip { axis: 0, sign: 1.0, corner: Some(i), at: center + Vec3::new(p[0], p[1], 0.0) }).collect()
                }
                ColliderShape2d::Circle => sides(center, Vec3::splat(c.size[0] * 0.5), 2),
                ColliderShape2d::Box | ColliderShape2d::Capsule => sides(center, Vec3::new(c.size[0], c.size[1], 0.0) * 0.5, 2),
            }
        }
    }
}

/// The smallest side a collider is dragged down to.
const SMALLEST: f32 = 0.01;

/// `shape` with `grip` dragged to `to` (in the object's own space before its scale). A box's
/// other side stays where it is; circles, spheres and capsules keep their centre. With `snap`,
/// sizes and corners go by tenths.
pub(crate) fn dragged(shape: &Shape, grip: Grip, to: Vec3, snap: bool) -> Shape {
    let tenths = |v: f32| if snap { (v * 10.0).round() / 10.0 } else { v };
    // A box's side: the other side stays, and the side never passes it.
    let side = |offset: f32, size: f32| -> (f32, f32) {
        let fixed = offset - grip.sign * size * 0.5;
        let length = tenths(grip.sign * (to[grip.axis] - fixed)).max(SMALLEST);
        (fixed + grip.sign * length * 0.5, length)
    };
    let across = |offset: f32| tenths(2.0 * (to[grip.axis] - offset).abs()).max(SMALLEST);
    match shape {
        Shape::Three(c) => {
            let mut c = c.clone();
            let a = grip.axis;
            match c.shape {
                ColliderShape::Box => (c.offset[a], c.size[a]) = side(c.offset[a], c.size[a]),
                ColliderShape::Plane if a != c.plane.normal() => (c.offset[a], c.size[a]) = side(c.offset[a], c.size[a]),
                ColliderShape::Plane => {}
                ColliderShape::Sphere => c.size = [across(c.offset[a]); 3],
                ColliderShape::Capsule if a == 1 => c.size[1] = across(c.offset[1]),
                ColliderShape::Capsule => {
                    let width = across(c.offset[a]);
                    (c.size[0], c.size[2]) = (width, width);
                }
                ColliderShape::Mesh | ColliderShape::Convex => {}
            }
            Shape::Three(c)
        }
        Shape::Two(c) => {
            let mut c = c.clone();
            let a = grip.axis.min(1);
            match (c.shape, grip.corner) {
                (ColliderShape2d::Polygon, Some(i)) => {
                    if let Some(point) = c.points.get_mut(i) {
                        *point = [tenths(to.x - c.offset[0]), tenths(to.y - c.offset[1])];
                    }
                }
                (ColliderShape2d::Box, _) => (c.offset[a], c.size[a]) = side(c.offset[a], c.size[a]),
                (ColliderShape2d::Circle, _) => {
                    let width = across(c.offset[a]);
                    c.size = [width, width];
                }
                _ => c.size[a] = across(c.offset[a]),
            }
            Shape::Two(c)
        }
    }
}

/// A collider grip being dragged.
#[derive(Clone, Debug)]
pub(crate) struct ColliderDrag {
    object: StableId,
    grip: Grip,
    start: Shape,
}

/// How near the pointer must be to a grip to take it, in points.
const GRIP_REACH: f32 = 9.0;

/// The tools the palette offers now: the handles always, and what the selection has.
pub(crate) fn offered(editor: &Editor) -> Vec<Tool> {
    let mut tools: Vec<Tool> = gizmo::Tool::ALL.iter().map(|t| Tool::Handles(*t)).collect();
    tools.push(Tool::Bounds);
    if editor.session.is_playing() {
        return tools;
    }
    if let Some(id) = editor.selected {
        if Shape::of(editor, id).is_some() {
            tools.push(Tool::Collider);
        }
        if editor.session.scene().get::<TileMap>(id).is_some() {
            tools.extend([Tool::Paint, Tool::Erase, Tool::PickTile]);
        }
        let ground = bayleaf_engine::modules::is_on(&editor.session, "terrain");
        if ground && editor.session.scene().get::<Terrain>(id).is_some() {
            tools.extend([Tool::SculptTerrain, Tool::PaintTerrain]);
        }
        if ground && editor.session.scene().get::<Scatter>(id).is_some() {
            tools.push(Tool::PaintScatter);
        }
        if crate::spline_tool::selected(editor).is_some() {
            tools.push(Tool::Spline);
        }
    }
    let plugins = crate::plugin_parts::offered_tools(editor).len().min(usize::from(u16::MAX));
    tools.extend((0..plugins).map(|i| Tool::Plugin(i as u16)));
    tools
}

/// The tool in use: a collider or tile tool while it is on and the selection has what it works
/// on, else the handles.
pub(crate) fn current(view: &SceneView, editor: &Editor) -> Tool {
    let offered = offered(editor);
    let brush = &editor.tiles.brush;
    let plugin = view.plugin_tool.as_ref().and_then(|chosen| crate::plugin_parts::offered_tools(editor).iter().position(|t| t.is(chosen)));
    let chosen = if let Some(index) = plugin {
        Tool::Plugin(index as u16)
    } else if view.collider_edit {
        Tool::Collider
    } else if view.spline_edit {
        Tool::Spline
    } else if view.bounds_tool {
        Tool::Bounds
    } else if let Some(kind) = view.terrain_tool {
        match kind {
            crate::terrain_brush::Kind::Sculpt => Tool::SculptTerrain,
            crate::terrain_brush::Kind::Paint => Tool::PaintTerrain,
            crate::terrain_brush::Kind::Scatter => Tool::PaintScatter,
        }
    } else if brush.painting && view.picking_tile {
        Tool::PickTile
    } else if brush.painting && brush.erase {
        Tool::Erase
    } else if brush.painting {
        Tool::Paint
    } else {
        Tool::Handles(view.tool)
    };
    if offered.contains(&chosen) { chosen } else { Tool::Handles(view.tool) }
}

/// Makes `tool` the one in use. The tile tools look at the map straight on, in the 2D view; the
/// ground brushes in the 3D view.
pub(crate) fn choose(view: &mut SceneView, editor: &mut Editor, tool: Tool) {
    view.plugin_tool = match tool {
        Tool::Plugin(index) => crate::plugin_parts::offered_tools(editor).get(usize::from(index)).map(|t| (t.plugin.clone(), t.name.clone())),
        _ => None,
    };
    let brush = &mut editor.tiles.brush;
    view.collider_edit = tool == Tool::Collider;
    view.spline_edit = tool == Tool::Spline;
    view.bounds_tool = tool == Tool::Bounds;
    view.picking_tile = tool == Tool::PickTile;
    view.terrain_tool = match tool {
        Tool::SculptTerrain => Some(crate::terrain_brush::Kind::Sculpt),
        Tool::PaintTerrain => Some(crate::terrain_brush::Kind::Paint),
        Tool::PaintScatter => Some(crate::terrain_brush::Kind::Scatter),
        _ => None,
    };
    if view.terrain_tool.is_some() {
        view.orbit.flat = false;
    }
    brush.painting = matches!(tool, Tool::Paint | Tool::Erase | Tool::PickTile);
    match tool {
        Tool::Handles(t) => view.tool = t,
        Tool::Paint => brush.erase = false,
        Tool::Erase => brush.erase = true,
        Tool::Bounds | Tool::Collider | Tool::PickTile | Tool::SculptTerrain | Tool::PaintTerrain | Tool::PaintScatter | Tool::Spline | Tool::Plugin(_) => {}
    }
    if brush.painting {
        view.orbit.flat = true;
    }
}

/// The keys of the offered tools, while the view has focus.
pub(crate) fn keys(view: &mut SceneView, editor: &mut Editor, ui: &egui::Ui) {
    for tool in offered(editor) {
        if let Some(key) = tool.key()
            && ui.input(|i| i.modifiers.is_none() && i.key_pressed(key))
        {
            choose(view, editor, tool);
        }
    }
}

/// Size of a palette button, in points.
pub(crate) const BUTTON: f32 = 30.0;
/// Room between the palette and the view's edges, and around its buttons.
pub(crate) const MARGIN: f32 = 8.0;
pub(crate) const PADDING: f32 = 4.0;

/// Length of the grip the palette is dragged by, in points.
pub(crate) const GRIP: f32 = 12.0;
/// Room between buttons, and what a gap between groups of tools adds.
pub(crate) const SPACING: f32 = 2.0;
pub(crate) const GAP: f32 = 5.0;

/// The palette's size with `tools` tools in `gaps` groups past the first, in a row when `horizontal`.
fn palette_size(tools: usize, gaps: usize, horizontal: bool) -> egui::Vec2 {
    let main = PADDING * 2.0 + GRIP + tools as f32 * BUTTON + gaps as f32 * GAP + (tools + gaps) as f32 * SPACING;
    let across = BUTTON + PADDING * 2.0;
    if horizontal { vec2(main, across) } else { vec2(across, main) }
}

/// Where a palette of `size` sits in `view` at `place`.
pub(crate) fn placed(view: Rect, size: egui::Vec2, place: PalettePlace) -> Rect {
    let along = if place.along.is_finite() { place.along.clamp(0.0, 1.0) } else { 0.0 };
    let inner = view.shrink(MARGIN);
    let room = (inner.size() - size).max(egui::Vec2::ZERO);
    let min = match place.edge {
        Edge::Left => pos2(inner.left(), inner.top() + room.y * along),
        Edge::Right => pos2(inner.right() - size.x, inner.top() + room.y * along),
        Edge::Top => pos2(inner.left() + room.x * along, inner.top()),
        Edge::Bottom => pos2(inner.left() + room.x * along, inner.bottom() - size.y),
    };
    Rect::from_min_size(min, size)
}

/// The place that puts the palette's grip under `pointer`, on the edge of `view` nearest to it.
/// `size` gives the palette's size for an edge (its row or column).
pub(crate) fn place_at(view: Rect, pointer: Pos2, size: impl Fn(bool) -> egui::Vec2) -> PalettePlace {
    let distances = [
        (Edge::Left, pointer.x - view.left()),
        (Edge::Right, view.right() - pointer.x),
        (Edge::Top, pointer.y - view.top()),
        (Edge::Bottom, view.bottom() - pointer.y),
    ];
    let edge = distances.iter().min_by(|a, b| a.1.total_cmp(&b.1)).map_or(Edge::Left, |d| d.0);
    let size = size(edge.is_horizontal());
    let inner = view.shrink(MARGIN);
    let room = inner.size() - size;
    // The grip's middle under the pointer.
    let to_grip = PADDING + GRIP / 2.0;
    let along = if edge.is_horizontal() { (pointer.x - to_grip - inner.left()) / room.x } else { (pointer.y - to_grip - inner.top()) / room.y };
    PalettePlace { edge, along: if along.is_finite() { along.clamp(0.0, 1.0) } else { 0.0 } }
}

/// The place an arrow key moves the palette to: along its edge in tenths, round a corner onto the
/// next edge at either end, or across the view to the edge the arrow points at.
pub(crate) fn nudged(place: PalettePlace, key: egui::Key) -> PalettePlace {
    use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
    let along = place.along.clamp(0.0, 1.0);
    let at_start = along <= 1e-3;
    let at_end = along >= 1.0 - 1e-3;
    let at = |edge, along| PalettePlace { edge, along };
    let step = |by: f32| ((along + by) * 10.0).round() / 10.0;
    match (place.edge.is_horizontal(), key) {
        // Along a side: up and down move, and at an end go round the corner.
        (false, ArrowUp) if at_start => at(Edge::Top, if place.edge == Edge::Left { 0.0 } else { 1.0 }),
        (false, ArrowDown) if at_end => at(Edge::Bottom, if place.edge == Edge::Left { 0.0 } else { 1.0 }),
        (false, ArrowUp) => at(place.edge, step(-0.1).max(0.0)),
        (false, ArrowDown) => at(place.edge, step(0.1).min(1.0)),
        (false, ArrowLeft) => at(Edge::Left, along),
        (false, ArrowRight) => at(Edge::Right, along),
        // Along the top or bottom: left and right move, and at an end go round the corner.
        (true, ArrowLeft) if at_start => at(Edge::Left, if place.edge == Edge::Top { 0.0 } else { 1.0 }),
        (true, ArrowRight) if at_end => at(Edge::Right, if place.edge == Edge::Top { 0.0 } else { 1.0 }),
        (true, ArrowLeft) => at(place.edge, step(-0.1).max(0.0)),
        (true, ArrowRight) => at(place.edge, step(0.1).min(1.0)),
        (true, ArrowUp) => at(Edge::Top, along),
        (true, ArrowDown) => at(Edge::Bottom, along),
        _ => place,
    }
}

/// Whether a gap separates `a` from the next tool `b`: between the tools every object has, the
/// collider's tool, the tile tools and the ground brushes.
fn gap_between(a: Tool, b: Tool) -> bool {
    group(a) != group(b)
}

fn group(tool: Tool) -> u8 {
    match tool {
        Tool::Handles(_) | Tool::Bounds => 0,
        Tool::Collider => 1,
        Tool::Paint | Tool::Erase | Tool::PickTile => 2,
        Tool::SculptTerrain | Tool::PaintTerrain | Tool::PaintScatter => 3,
        Tool::Spline => 4,
        Tool::Plugin(_) => 5,
    }
}

/// The palette at its place on an edge of `view_rect` (a row on the top or bottom edge, a column
/// on the sides), with a grip that drags it to another place; returns the area it covers.
pub(crate) fn palette(ui: &mut egui::Ui, view: &mut SceneView, editor: &mut Editor, view_rect: Rect) -> Rect {
    let tools = offered(editor);
    let now = current(view, editor);
    let plugin_tools = crate::plugin_parts::offered_tools(editor);
    let t = theme::tokens(ui);
    let gaps = tools.windows(2).filter(|w| gap_between(w[0], w[1])).count();
    let size = |horizontal: bool| palette_size(tools.len(), gaps, horizontal);
    let place = editor.personalization.palette;
    let horizontal = place.edge.is_horizontal();
    let area = placed(view_rect, size(horizontal), place);
    let painter = ui.painter_at(view_rect);
    painter.rect(area, theme::RADIUS, t.panel, Stroke::new(1.0, t.divider), egui::StrokeKind::Inside);

    // The grip: dragged, the palette follows to the nearest edge; arrows move it by keyboard.
    let inner = area.shrink(PADDING);
    let grip_rect = if horizontal { Rect::from_min_size(inner.min, vec2(GRIP, BUTTON)) } else { Rect::from_min_size(inner.min, vec2(BUTTON, GRIP)) };
    let grip = ui.interact(grip_rect, egui::Id::unique("bayleaf scene palette grip"), egui::Sense::click_and_drag());
    let name = tl("Move Palette");
    grip.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let where_now = tl(place.edge.label());
    ui.ctx().accesskit_node_builder(grip.id, |node| node.set_value(where_now));
    let mut moved = None;
    if grip.dragged()
        && let Some(pointer) = grip.interact_pointer_pos()
    {
        moved = Some(place_at(view_rect, pointer, size));
    }
    if grip.has_focus() {
        for key in [egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowLeft, egui::Key::ArrowRight] {
            if ui.input(|i| i.key_pressed(key)) {
                moved = Some(nudged(moved.unwrap_or(place), key));
            }
        }
        ui.memory_mut(|m| m.set_focus_lock_filter(grip.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false }));
    }
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(if grip.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
    }
    let dots = if grip.hovered() || grip.dragged() || grip.has_focus() { t.text } else { t.text_muted };
    for i in 0..3 {
        for j in 0..2 {
            let (a, b) = ((i as f32 - 1.0) * 5.0, (j as f32 - 0.5) * 4.0);
            let offset = if horizontal { vec2(b, a) } else { vec2(a, b) };
            painter.circle_filled(grip_rect.center() + offset, 1.2, dots);
        }
    }
    if grip.has_focus() {
        painter.rect_stroke(grip_rect.expand(1.0), theme::RADIUS, Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
    }
    let grip = grip.on_hover_text(tl("Drag to another place on any edge of the view; with the keyboard, the arrows move it along an edge and onto the others"));
    if let Some(moved) = moved.filter(|m| *m != place) {
        editor.personalization.palette = moved;
        grip.ctx.request_repaint();
    }

    let mut chosen = None;
    let (layout, spacing) = if horizontal {
        (egui::Layout::left_to_right(egui::Align::Center), vec2(SPACING, 0.0))
    } else {
        (egui::Layout::top_down(egui::Align::Center), vec2(0.0, SPACING))
    };
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(layout), |ui| {
        ui.spacing_mut().item_spacing = spacing;
        // Room for the grip, drawn above.
        ui.allocate_exact_size(grip_rect.size(), egui::Sense::hover());
        let mut last: Option<Tool> = None;
        for tool in &tools {
            if let Some(last) = last
                && gap_between(last, *tool)
            {
                let (gap, _) = ui.allocate_exact_size(if horizontal { vec2(GAP, BUTTON) } else { vec2(BUTTON, GAP) }, egui::Sense::hover());
                let line = Stroke::new(1.0, t.divider);
                if horizontal {
                    ui.painter().vline(gap.center().x, gap.y_range().shrink(4.0), line);
                } else {
                    ui.painter().hline(gap.x_range().shrink(4.0), gap.center().y, line);
                }
            }
            last = Some(*tool);
            let looks = match tool {
                Tool::Plugin(index) => match plugin_tools.get(usize::from(*index)) {
                    Some(plugin) => Looks {
                        label: plugin.label.clone(),
                        hint: crate::i18n::tf("{hint} (from the plugin {plugin})", &[("hint", &plugin.hint), ("plugin", &plugin.plugin_name)]),
                        icon: Icon::named(&plugin.icon).unwrap_or(Icon::Brush),
                    },
                    None => continue,
                },
                tool => Looks { label: tl(tool.label()).to_owned(), hint: tl(tool.hint()).to_owned(), icon: Icon::Tool(*tool) },
            };
            if tool_button(ui, *tool, &looks, now == *tool).clicked() {
                chosen = Some(*tool);
            }
        }
    });
    if let Some(tool) = chosen {
        choose(view, editor, tool);
    }
    area
}

/// How a tool's button looks: its name, its hint and its picture (translated, or as a plugin gives
/// them).
struct Looks {
    label: String,
    hint: String,
    icon: Icon,
}

/// One tool's button: its picture, filled in the accent colour while it is in use.
fn tool_button(ui: &mut egui::Ui, tool: Tool, looks: &Looks, on: bool) -> egui::Response {
    let t = theme::tokens(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), egui::Sense::click());
    let label = looks.label.as_str();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    let fill = if on {
        t.accent
    } else if response.is_pointer_button_down_on() {
        t.control_active
    } else if response.hovered() {
        t.control_hover
    } else {
        t.panel
    };
    let ink = if on { t.on_accent } else { t.text };
    let painter = ui.painter();
    painter.rect_filled(rect, theme::RADIUS, fill);
    if response.has_focus() {
        painter.rect_stroke(rect.expand(1.0), theme::RADIUS, Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
    }
    draw_icon(painter, looks.icon, rect.shrink(7.0), Stroke::new(1.6, ink));
    match tool.key() {
        Some(key) => response.on_hover_text(tf("{tool} ({key}): {hint}", &[("tool", label), ("key", key.name()), ("hint", &looks.hint)])),
        None => response.on_hover_text(tf("{tool}: {hint}", &[("tool", label), ("hint", &looks.hint)])),
    }
}

/// The picture, drawn in `r`.
fn draw_icon(painter: &egui::Painter, icon: Icon, r: Rect, stroke: Stroke) {
    let c = r.center();
    let (w, h) = (r.width() * 0.5, r.height() * 0.5);
    let arrow_head = |tip: Pos2, dir: egui::Vec2| {
        let side = vec2(-dir.y, dir.x);
        painter.line_segment([tip, tip - dir * 3.5 + side * 3.0], stroke);
        painter.line_segment([tip, tip - dir * 3.5 - side * 3.0], stroke);
    };
    let tool = match icon {
        Icon::Tool(tool) => tool,
        Icon::Brush => {
            // A stroke along the bottom, and the brush's round tip at its end.
            let stroke_line: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let x = i as f32 / 12.0;
                    pos2(r.left() + x * r.width() * 0.7, r.bottom() - h * 0.25 - (x * std::f32::consts::PI * 1.5).sin() * h * 0.2)
                })
                .collect();
            painter.add(egui::Shape::line(stroke_line, stroke));
            painter.circle_stroke(pos2(r.right() - w * 0.4, r.top() + h * 0.45), w * 0.4, stroke);
            return;
        }
        Icon::Place => {
            // A pin standing on a line of ground.
            let head = pos2(c.x, r.top() + h * 0.45);
            painter.circle_stroke(head, w * 0.42, stroke);
            painter.line_segment([pos2(c.x, head.y + w * 0.42), pos2(c.x, r.bottom())], stroke);
            painter.line_segment([pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())], Stroke::new(1.0, stroke.color.gamma_multiply(0.6)));
            return;
        }
        Icon::Spin => {
            // An object in the middle, and an arrow most of the way round it.
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(w * 0.7, h * 0.7)),
                1.0,
                Stroke::new(1.0, stroke.color.gamma_multiply(0.7)),
                egui::StrokeKind::Middle,
            );
            let points: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = 0.4 + i as f32 / 20.0 * 4.8;
                    c + vec2(a.cos() * w, a.sin() * h * 0.45)
                })
                .collect();
            let (end, before) = (points[points.len() - 1], points[points.len() - 2]);
            painter.add(egui::Shape::line(points, stroke));
            arrow_head(end, (end - before).normalized());
            return;
        }
    };
    match tool {
        // A plugin's tool shows the picture it names, never its own.
        Tool::Plugin(_) => {}
        Tool::Handles(gizmo::Tool::Move) => {
            painter.line_segment([pos2(r.left(), c.y), pos2(r.right(), c.y)], stroke);
            painter.line_segment([pos2(c.x, r.top()), pos2(c.x, r.bottom())], stroke);
            for dir in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                arrow_head(c + vec2(dir.x * w, dir.y * h), dir);
            }
        }
        Tool::Handles(gizmo::Tool::Rotate) => {
            let points: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = -0.6 + i as f32 / 20.0 * 5.0;
                    c + vec2(a.cos(), a.sin()) * w * 0.9
                })
                .collect();
            let (end, before) = (points[points.len() - 1], points[points.len() - 2]);
            painter.add(egui::Shape::line(points, stroke));
            arrow_head(end, (end - before).normalized());
        }
        Tool::Handles(gizmo::Tool::Scale) => {
            let small = Rect::from_min_size(pos2(r.left(), r.bottom() - h), vec2(w, h));
            painter.rect_stroke(small, 1.0, stroke, egui::StrokeKind::Middle);
            painter.rect_stroke(r, 1.0, Stroke::new(1.0, stroke.color.gamma_multiply(0.6)), egui::StrokeKind::Middle);
            painter.line_segment([small.right_top(), r.right_top()], stroke);
            arrow_head(r.right_top(), vec2(1.0, -1.0).normalized());
        }
        Tool::Bounds => {
            let shape = r.shrink(2.0);
            painter.rect_stroke(shape, 0.0, Stroke::new(1.0, stroke.color.gamma_multiply(0.8)), egui::StrokeKind::Middle);
            for at in [shape.left_top(), shape.right_top(), shape.left_bottom(), shape.right_bottom()] {
                painter.rect_stroke(Rect::from_center_size(at, vec2(4.5, 4.5)), 0.0, stroke, egui::StrokeKind::Middle);
            }
            painter.circle_filled(shape.center(), 1.6, stroke.color);
        }
        Tool::Collider => {
            let shape = r.shrink(2.0);
            painter.rect_stroke(shape, 2.0, stroke, egui::StrokeKind::Middle);
            for at in [shape.left_center(), shape.right_center(), shape.center_top(), shape.center_bottom()] {
                painter.rect_filled(Rect::from_center_size(at, vec2(4.5, 4.5)), 0.0, stroke.color);
            }
        }
        Tool::Paint => {
            let cell = Rect::from_min_size(r.min, vec2(w, h));
            painter.rect_filled(cell, 1.0, stroke.color);
            for (x, y) in [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                painter.rect_stroke(cell.translate(vec2(w * x, h * y)), 1.0, Stroke::new(1.0, stroke.color.gamma_multiply(0.6)), egui::StrokeKind::Inside);
            }
        }
        Tool::Erase => {
            let cell = Rect::from_center_size(c, vec2(w * 1.6, h * 1.6));
            painter.rect_stroke(cell, 1.0, Stroke::new(1.0, stroke.color.gamma_multiply(0.6)), egui::StrokeKind::Inside);
            let x = cell.shrink(3.0);
            painter.line_segment([x.left_top(), x.right_bottom()], stroke);
            painter.line_segment([x.right_top(), x.left_bottom()], stroke);
        }
        Tool::PickTile => {
            painter.circle_stroke(c, w * 0.6, stroke);
            for dir in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                painter.line_segment([c + dir * w * 0.3, c + dir * w], stroke);
            }
        }
        Tool::SculptTerrain => {
            // A hill, and an arrow up from it.
            let hill: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let x = i as f32 / 16.0;
                    pos2(r.left() + x * r.width(), r.bottom() - (x * std::f32::consts::PI).sin() * h * 0.9)
                })
                .collect();
            painter.add(egui::Shape::line(hill, stroke));
            let top = pos2(c.x, r.top());
            painter.line_segment([pos2(c.x, c.y + h * 0.1), top], stroke);
            arrow_head(top, vec2(0.0, -1.0));
        }
        Tool::PaintTerrain => {
            // Ground in two shades, and a brush's round tip over it.
            let ground = Rect::from_min_max(pos2(r.left(), c.y + h * 0.3), r.max);
            painter.rect_filled(Rect::from_min_max(ground.min, pos2(c.x, ground.bottom())), 1.0, stroke.color);
            painter.rect_stroke(ground, 1.0, Stroke::new(1.0, stroke.color.gamma_multiply(0.6)), egui::StrokeKind::Inside);
            painter.circle_stroke(pos2(c.x + w * 0.35, r.top() + h * 0.5), w * 0.45, stroke);
        }
        Tool::Spline => {
            // A curve through three points.
            let (a, b, d) = (pos2(r.left(), r.bottom()), pos2(c.x, r.top() + h * 0.4), pos2(r.right(), r.top()));
            let curve: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    let u = 1.0 - t;
                    let p = a.to_vec2() * (u * u) + b.to_vec2() * (2.0 * u * t) + d.to_vec2() * (t * t);
                    p.to_pos2()
                })
                .collect();
            painter.add(egui::Shape::line(curve, stroke));
            for at in [a, d] {
                painter.rect_filled(Rect::from_center_size(at, vec2(4.5, 4.5)), 0.0, stroke.color);
            }
            painter.circle_stroke(b, 2.2, stroke);
        }
        Tool::PaintScatter => {
            // Three little trees.
            for (x, s) in [(-0.55, 0.7), (0.0, 1.0), (0.55, 0.8)] {
                let base = pos2(c.x + x * w, r.bottom());
                let tip = pos2(base.x, r.bottom() - r.height() * s);
                let half = w * 0.28;
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, pos2(base.x + half, base.y - 2.0), pos2(base.x - half, base.y - 2.0)],
                    stroke.color,
                    Stroke::NONE,
                ));
                painter.line_segment([pos2(base.x, base.y - 2.0), base], stroke);
            }
        }
    }
}

/// The selected object's collider and where it is, while Edit Collider is in use.
pub(crate) fn collider_target(view: &SceneView, editor: &Editor) -> Option<(StableId, Shape, DMat4)> {
    if current(view, editor) != Tool::Collider {
        return None;
    }
    let id = editor.selected?;
    Some((id, Shape::of(editor, id)?, editor.session.scene().world_matrix(id)?))
}

/// The grips of the collider, as `(grip, screen point)`.
fn shown_grips(projector: &Projector, shape: &Shape, world: DMat4) -> Vec<(Grip, Pos2)> {
    let m = projector.relative(world);
    grips(shape).into_iter().filter_map(|g| Some((g, projector.project(m.transform_point3(g.at))?))).collect()
}

/// Where the pointer drags `grip` to, in the object's own space before its scale: on the object's
/// plane for a 2D collider, along the grip's axis for a 3D one.
fn grip_target(projector: &Projector, shape: &Shape, world: DMat4, grip: Grip, pointer: Pos2) -> Option<Vec3> {
    let m = projector.relative(world);
    let at = m.transform_point3(grip.at);
    let normal = match shape {
        Shape::Two(_) => m.transform_vector3(Vec3::Z),
        Shape::Three(_) => {
            // The plane along the axis that faces the camera most.
            let axis = m.transform_vector3(Vec3::AXES[grip.axis]).normalize_or_zero();
            let to_eye = (projector.eye - at).normalize_or_zero();
            let across = axis.cross(to_eye);
            if across.length_squared() < 1e-8 {
                return None;
            }
            axis.cross(across)
        }
    };
    let hit = projector.on_plane(pointer, at, normal.normalize_or_zero())?;
    let local = m.inverse().transform_point3(hit);
    local.is_finite().then_some(local)
}

/// Grips on the collider; dragging one resizes it, as one undo step. Returns whether a grip is
/// held or under the pointer, so the view neither moves nor selects.
pub(crate) fn edit_collider(
    view: &mut SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    projector: &Projector,
    (id, shape, world): (StableId, Shape, DMat4),
) -> bool {
    let grips = shown_grips(projector, &shape, world);
    let pointer = if response.drag_started() { ui.input(|i| i.pointer.press_origin()) } else { response.hover_pos() };
    let near = pointer
        .and_then(|p| grips.iter().filter(|(_, at)| at.distance(p) <= GRIP_REACH).min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p))).map(|(g, _)| *g));
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(grip) = near
    {
        view.collider_drag = Some(ColliderDrag { object: id, grip, start: shape.clone() });
    }
    if let Some(drag) = view.collider_drag.clone() {
        if let Some(pointer) = response.interact_pointer_pos().or_else(|| response.hover_pos())
            && drag.object == id
            && let Some(to) = grip_target(projector, &drag.start, world, drag.grip, pointer)
        {
            let moved = dragged(&drag.start, drag.grip, to, ui.input(|i| i.modifiers.command));
            if moved != shape {
                let key = format!("collider {}", editor.gesture);
                editor.dispatch("scene.component.set", &serde_json::json!({ "id": id, "component": moved.component(), "value": moved.value() }), Some(&key));
            }
        }
        if !response.dragged() {
            view.collider_drag = None;
            editor.gesture += 1;
        }
    }
    let t = theme::tokens(ui);
    let painter = ui.painter().with_clip_rect(response.rect);
    let held = view.collider_drag.as_ref().map(|d| d.grip);
    let now = Shape::of(editor, id);
    let shown = now.as_ref().unwrap_or(&shape);
    let m = projector.relative(world);
    for (grip, at) in shown_grips(projector, shown, world) {
        let lit = held.is_some_and(|h| h.axis == grip.axis && h.sign == grip.sign && h.corner == grip.corner) || (held.is_none() && near == Some(grip));
        let size = if lit { 10.0 } else { 8.0 };
        // A grip behind a surface is hollow and fainter, unless it is held or under the pointer.
        let hidden = crate::overlay::hidden_mark(projector, m.transform_point3(grip.at), lit);
        let (fill, edge) = crate::overlay::mark(if lit { t.accent } else { t.axis_y }, Stroke::new(1.0, t.backdrop), hidden);
        painter.rect(Rect::from_center_size(at, vec2(size, size)), 1.0, fill, edge, egui::StrokeKind::Outside);
    }
    view.collider_drag.is_some() || near.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grip(shape: &Shape, axis: usize, sign: f32) -> Grip {
        grips(shape).into_iter().find(|g| g.axis == axis && g.sign == sign).unwrap()
    }

    #[test]
    fn every_icon_a_plugins_tool_may_name_has_a_picture() {
        for name in bayleaf_engine::plugins::editor_parts::ICONS {
            assert!(Icon::named(name).is_some(), "{name}");
        }
        assert!(Icon::named("teapot").is_none());
    }

    #[test]
    fn dragging_a_boxs_side_moves_that_side_alone_and_never_past_the_other() {
        let start = Shape::Two(Collider2d { size: [2.0, 1.0], offset: [0.0, 0.0], ..Collider2d::default() });
        let right = grip(&start, 0, 1.0);
        let Shape::Two(wider) = dragged(&start, right, Vec3::new(2.0, 0.3, 0.0), false) else { panic!() };
        let (left, new_right) = (wider.offset[0] - wider.size[0] / 2.0, wider.offset[0] + wider.size[0] / 2.0);
        assert!((left - -1.0).abs() < 1e-5 && (new_right - 2.0).abs() < 1e-5, "the left side stays: {wider:?}");
        assert_eq!(wider.size[1], 1.0, "the other axis keeps its size");
        let Shape::Two(flipped) = dragged(&start, right, Vec3::new(-5.0, 0.0, 0.0), false) else { panic!() };
        assert!(flipped.size[0] > 0.0 && flipped.offset[0] - flipped.size[0] / 2.0 > -1.0 - 1e-5, "it stops at the other side: {flipped:?}");
    }

    #[test]
    fn the_palette_goes_to_the_edge_nearest_the_pointer_and_lies_along_it() {
        let view = Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 600.0));
        let size = |horizontal: bool| palette_size(5, 1, horizontal);
        for (pointer, edge) in
            [(pos2(110.0, 300.0), Edge::Left), (pos2(890.0, 400.0), Edge::Right), (pos2(500.0, 60.0), Edge::Top), (pos2(300.0, 640.0), Edge::Bottom)]
        {
            let place = place_at(view, pointer, size);
            assert_eq!(place.edge, edge, "{pointer:?}");
            let shown = placed(view, size(edge.is_horizontal()), place);
            assert!(view.contains_rect(shown), "inside the view: {shown:?}");
            assert_eq!(shown.width() > shown.height(), edge.is_horizontal(), "a row on the top and bottom, a column on the sides");
            // Its grip, at its start, is where the pointer let go along the edge.
            let grip = if edge.is_horizontal() { shown.left() + PADDING + GRIP / 2.0 - pointer.x } else { shown.top() + PADDING + GRIP / 2.0 - pointer.y };
            assert!(grip.abs() < 1.0, "the grip stays under the pointer: {grip}");
        }
    }

    #[test]
    fn arrows_move_the_palette_along_its_edge_round_the_corners_and_across() {
        use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
        let start = PalettePlace { edge: Edge::Left, along: 0.0 };
        let down = nudged(start, ArrowDown);
        assert!(down.edge == Edge::Left && down.along > 0.0, "{down:?}");
        assert_eq!(nudged(start, ArrowRight).edge, Edge::Right, "across to the other side");
        let top = nudged(start, ArrowUp);
        assert_eq!(top, PalettePlace { edge: Edge::Top, along: 0.0 }, "round the corner it was at");
        // Round the view by arrows alone: along the top, down the right, back along the bottom and
        // up the left side.
        let mut place = top;
        let mut seen = vec![place.edge];
        for key in [ArrowRight, ArrowDown, ArrowLeft, ArrowUp] {
            for _ in 0..11 {
                place = nudged(place, key);
            }
            seen.push(place.edge);
        }
        assert_eq!(seen, [Edge::Top, Edge::Right, Edge::Bottom, Edge::Left, Edge::Top], "every edge in turn");
    }

    #[test]
    fn a_sphere_keeps_its_centre_and_a_polygon_corner_goes_where_it_is_dragged() {
        let ball = Shape::Three(Collider { shape: ColliderShape::Sphere, size: [1.0; 3], offset: [0.0, 1.0, 0.0], ..Collider::default() });
        let Shape::Three(bigger) = dragged(&ball, grip(&ball, 1, 1.0), Vec3::new(0.0, 2.5, 0.0), true) else { panic!() };
        assert_eq!(bigger.offset, [0.0, 1.0, 0.0]);
        assert!(bigger.size[0] > 1.0 && bigger.size.iter().all(|s| *s == bigger.size[0]), "{bigger:?}");
        let triangle = Shape::Two(Collider2d { shape: ColliderShape2d::Polygon, offset: [1.0, 0.0], ..Collider2d::default() });
        let corner = grips(&triangle).into_iter().find(|g| g.corner == Some(2)).unwrap();
        let Shape::Two(moved) = dragged(&triangle, corner, Vec3::new(1.2, 0.9, 0.0), false) else { panic!() };
        assert!((moved.points[2][0] - 0.2).abs() < 1e-5 && (moved.points[2][1] - 0.9).abs() < 1e-5, "{moved:?}");
        assert_eq!(moved.points[0], [-0.5, -0.5], "the other corners stay");
    }
}
