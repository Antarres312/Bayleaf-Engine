//! The Editor Guide (Help > Editor Guide, F1): how to work the editor, in sections, so the panels
//! themselves carry no paragraphs of instructions. Each section opens and closes by keyboard as
//! well as by pointer.

use crate::i18n::tl;
use crate::theme;

/// The guide's sections: a heading and its paragraphs (English, translated when shown).
pub(crate) const SECTIONS: &[(&str, &[&str])] = &[
    (
        "Scene view",
        &[
            "Drag: select an area · Alt+drag: orbit · Middle-drag: pan · Right-drag: fly · Scroll: zoom · Click: select",
            "With the Turntable right-drag preference: Drag: select an area · Right-drag: orbit · Shift+right-drag or middle-drag: pan · Scroll: zoom · Click: select",
            "While flying: W A S D: move · Q E: down, up · Shift: faster · Scroll: speed",
            "A left drag selects the objects inside a rectangle; Alt and a left drag orbits, the middle button pans.",
        ],
    ),
    (
        "Snapping",
        &[
            "Hold Shift while dragging to go in these steps; Ctrl and Shift, a tenth of them.",
            "Dragging a box's sides: Alt grows it from the centre.",
            "The steps are set in the Scene view's Snap menu.",
        ],
    ),
    (
        "Inspector",
        &[
            "Drag a script from the Project panel onto the Inspector to add it to the selected object.",
            "With several objects selected, Delete, Duplicate, Copy and the handles in the scene view act on all of them; the fields change only the object shown.",
        ],
    ),
    (
        "Input",
        &[
            "An Input Map holds maps, each with its actions; one map is active at a time. Objects can carry their own with an Input Map component.",
            "Code and visual scripts name an action Map/Action (Player/Jump), or just Jump for the active map.",
            "Bindings: key:W, mouse:Left, mouse:MoveX+ (the pointer moving right), mouse:DeltaX (the mouse's own motion, also while the pointer is locked), mouse:WheelUp, pad:South, axis:LeftX+, separated by commas.",
        ],
    ),
    (
        "Layers",
        &[
            "Each object is on one layer, chosen in the Inspector under its name. Name a layer to offer it there; clear a name to stop offering it.",
            "Objects on two layers that do not meet pass through each other and never touch. Rays and areas look on the layers they are given.",
        ],
    ),
    (
        "Interfaces",
        &[
            "Within each kind of rule (kind, then class, then name) later rules win; an element's own style comes last.",
            "Lengths carry their unit: 12px, 50% or auto. Colours are #rrggbb or #rrggbbaa.",
            "The root element fills what its size says; give it a width and height of 100% to fill the screen.",
        ],
    ),
    (
        "Project settings",
        &[
            "Play mode uses the project's physics, layer and input settings from its next start.",
            "A new project's preset turns its modules on; change them in the Modules window (Window > Modules…), which says what each one adds and needs.",
            "The Scene and Game views show graphics settings at once; the exported game and scene renders use them too.",
        ],
    ),
    (
        "Project panel",
        &[
            "Click: select · Ctrl+click: add or take out · Shift+click: select a range · Drag on empty space: select an area · Ctrl+A: select all · Escape: select none",
            "Keys: the arrows move between files, Shift and an arrow selects as it goes, Space adds or takes out the file with the keyboard.",
            "Drag one of the selected files onto a folder to move them all there; the badge by the pointer says how many. A field that names one file takes one at a time.",
            "Delete, Duplicate (Ctrl+D) and Copy Relative Path act on every file selected; what works on one file only is off until one is selected.",
        ],
    ),
    (
        "Importing files",
        &[
            "Each image, model and sound brought into the project starts with the import defaults in Project Settings > Import. To give a file brought in earlier the current defaults, choose Apply Import Defaults on it in the Project panel.",
        ],
    ),
    (
        "Scripts",
        &[
            "With more than one script thread, each script reads other objects and the game's values as the step began, and what it changes shows when the step ends. Takes effect when play starts.",
            "A script whose call runs longer than the longest call stops, with a message in the Console. Native scripts have no limit.",
        ],
    ),
    ("Colour lookup", &["A lookup image maps each colour to another: recolour the neutral one in an image editor and the picture follows."]),
];

/// Draws the guide.
pub(crate) fn show(ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        ui.heading(tl("Editor Guide"));
        ui.add_space(theme::GAP);
        for (heading, paragraphs) in SECTIONS {
            egui::CollapsingHeader::new(egui::RichText::new(tl(heading)).strong()).id_salt(heading).default_open(true).show(ui, |ui| {
                for paragraph in *paragraphs {
                    ui.add(egui::Label::new(egui::RichText::new(tl(paragraph)).color(t.text)).wrap());
                    ui.add_space(4.0);
                }
            });
        }
    });
}
