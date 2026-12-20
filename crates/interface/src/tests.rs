use super::*;

/// Every character half the font size wide; lines wrap at whole characters.
struct Monospace;

impl TextMeasure for Monospace {
    fn text(&self, text: &str, style: &Style, wrap: Option<f32>) -> [f32; 2] {
        let font_size = style.font_size;
        let per = font_size * 0.5;
        let chars = text.chars().count() as f32;
        let line = font_size * 1.25;
        match wrap {
            Some(width) if width >= per && chars * per > width => {
                let per_line = (width / per).floor().max(1.0);
                [per_line * per, (chars / per_line).ceil() * line]
            }
            _ => [chars * per, if text.is_empty() { 0.0 } else { line }],
        }
    }

    fn image(&self, _path: &str) -> Option<[f32; 2]> {
        Some([64.0, 32.0])
    }
}

fn element(kind: Kind, name: &str, style: &[(&str, &str)]) -> Element {
    let mut e = Element::new(kind);
    e.name = name.to_owned();
    e.style = style.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    e
}

fn placed<'a>(all: &'a [Placed<'a>], name: &str) -> &'a Placed<'a> {
    all.iter().find(|p| p.element.name == name).unwrap_or_else(|| panic!("{name} is not placed"))
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x - 0.01 && inner.y >= outer.y - 0.01 && inner.right() <= outer.right() + 0.01 && inner.bottom() <= outer.bottom() + 0.01
}

#[test]
fn layout_files_are_checked_and_say_what_is_wrong() {
    let starter = Layout::starter();
    assert_eq!(Layout::from_text(&starter.to_text()).unwrap(), starter, "a written layout reads back the same");

    let mut text_with_children = Layout::starter();
    text_with_children.root.children[0].children.push(Element::new(Kind::Text));
    assert!(text_with_children.validate().unwrap_err().contains("holds other elements"));

    let mut twice = Layout::starter();
    twice.root.children[1].name = "Title".to_owned();
    assert!(twice.validate().unwrap_err().contains("named"));

    for (property, value) in [("width", "12"), ("color", "red"), ("gap", "5%"), ("float", "left"), ("fontSize", "1px"), ("grow", "-1")] {
        let mut bad = Layout::starter();
        bad.root.style.insert(property.to_owned(), value.to_owned());
        assert!(bad.validate().is_err(), "{property}: {value} is refused");
    }

    let two_picks = r#"{"format": "bayleaf.style", "version": 1, "rules": [{"kind": "button", "class": "big", "set": {}}]}"#;
    assert!(StyleSheet::from_text(two_picks).unwrap_err().contains("exactly one"));
    let deep = (0..MAX_DEPTH + 1).fold(Element::new(Kind::Text), |inner, _| {
        let mut outer = Element::new(Kind::Panel);
        outer.children.push(inner);
        outer
    });
    let deep = Layout { root: deep, ..Layout::starter() };
    assert!(deep.validate().is_err(), "nesting has a limit");

    let mut menu = Layout::starter();
    menu.root.bind = crate::LANGUAGE_MENU.to_owned();
    assert!(menu.validate().is_ok(), "a panel holds the language menu's buttons");
    menu.root.children[0].bind = crate::LANGUAGE_MENU.to_owned();
    assert!(menu.validate().unwrap_err().contains("language menu"), "a text cannot hold them");
}

#[test]
fn styles_cascade_kind_then_class_then_name_then_the_elements_own() {
    let sheet = StyleSheet::from_text(
        r##"{"format": "bayleaf.style", "version": 1, "rules": [
            {"name": "Go", "set": {"color": "#00ff00"}},
            {"class": "loud", "set": {"color": "#ff0000", "fontSize": "30px"}},
            {"kind": "button", "set": {"color": "#0000ff", "radius": "2px", "fontSize": "20px"}}
        ]}"##,
    )
    .unwrap();
    let mut button = element(Kind::Button, "Go", &[]);
    button.classes.push("loud".to_owned());
    let style = Style::of(&button, std::slice::from_ref(&sheet));
    assert_eq!(style.color, Color([0, 255, 0, 255]), "the name rule wins over class and kind, whatever the order in the file");
    assert_eq!(style.font_size, 30.0, "the class rule wins over the kind rule");
    assert_eq!(style.radius, 2.0, "the kind rule still sets what nothing later sets");
    button.style.insert("color".to_owned(), "#ffffff".to_owned());
    assert_eq!(Style::of(&button, &[sheet]).color, Color([255, 255, 255, 255]), "the element's own style comes last");
}

#[test]
fn a_row_shares_the_room_left_by_grow_and_keeps_fixed_sizes() {
    let mut root = element(Kind::Row, "Bar", &[("width", "400px"), ("height", "50px"), ("gap", "10px")]);
    root.children = vec![
        element(Kind::Panel, "Fixed", &[("width", "100px")]),
        element(Kind::Panel, "One", &[("grow", "1")]),
        element(Kind::Panel, "Three", &[("grow", "3")]),
    ];
    let all = layout(&root, &[], [800.0, 600.0], 1.0, &Monospace);
    let (bar, fixed, one, three) = (placed(&all, "Bar"), placed(&all, "Fixed"), placed(&all, "One"), placed(&all, "Three"));
    assert!((fixed.rect.w - 100.0).abs() < 0.01, "a fixed size is kept");
    assert!(three.rect.w > one.rect.w * 2.9 && three.rect.w < one.rect.w * 3.1, "grow 3 takes three times grow 1's share");
    assert!(one.rect.x >= fixed.rect.right() + 9.9 && three.rect.x >= one.rect.right() + 9.9, "the gap lies between them");
    assert!((three.rect.right() - bar.rect.right()).abs() < 0.01, "together they fill the row");
    assert!(one.rect.h == bar.rect.h, "they stretch across by default");
}

#[test]
fn a_column_centres_its_children_and_hidden_ones_take_no_room() {
    let mut root = element(Kind::Column, "Screen", &[("width", "100%"), ("height", "100%"), ("alignItems", "center"), ("justify", "center")]);
    let mut title = element(Kind::Text, "Title", &[]);
    title.text = "Hello".to_owned();
    let gone = element(Kind::Panel, "Gone", &[("height", "200px"), ("visible", "false")]);
    let mut start = element(Kind::Button, "Start", &[]);
    start.text = "Start".to_owned();
    root.children = vec![title, gone, start];
    let all = layout(&root, &[], [800.0, 600.0], 1.0, &Monospace);
    assert!(all.iter().all(|p| p.element.name != "Gone"), "a hidden element is not placed");
    let (screen, title, start) = (placed(&all, "Screen"), placed(&all, "Title"), placed(&all, "Start"));
    assert_eq!((screen.rect.w, screen.rect.h), (800.0, 600.0), "100% of the screen");
    let middle = |r: Rect| r.x + r.w / 2.0;
    assert!((middle(title.rect) - 400.0).abs() < 0.5 && (middle(start.rect) - 400.0).abs() < 0.5, "centred across");
    let top_gap = title.rect.y;
    let bottom_gap = 600.0 - start.rect.bottom();
    assert!((top_gap - bottom_gap).abs() < 0.5, "centred along: {top_gap} and {bottom_gap}");
    assert!(start.rect.y >= title.rect.bottom(), "the button comes after the title, with no room kept for the hidden panel between");
    assert!(start.rect.w > 5.0 * 9.0, "a button is wider than its text, by its padding");
}

#[test]
fn too_little_room_shrinks_children_to_fit_and_shares_follow_the_parent() {
    let mut root = element(Kind::Row, "Narrow", &[("width", "300px"), ("height", "40px")]);
    root.children = vec![element(Kind::Panel, "A", &[("width", "200px"), ("shrink", "1")]), element(Kind::Panel, "B", &[("width", "200px"), ("shrink", "1")])];
    let all = layout(&root, &[], [800.0, 600.0], 1.0, &Monospace);
    let narrow = placed(&all, "Narrow").rect;
    assert!(all.iter().all(|p| inside(p.rect, narrow)), "everything fits inside the row");
    // Without a shrink of their own, boxes keep their size and run past the row instead of
    // cutting what they hold.
    root.children = vec![element(Kind::Panel, "A", &[("width", "200px")]), element(Kind::Panel, "B", &[("width", "200px")])];
    let all = layout(&root, &[], [800.0, 600.0], 1.0, &Monospace);
    assert!(all.iter().filter(|p| p.element.kind == Kind::Panel).all(|p| (p.rect.w - 200.0).abs() < 0.01));

    let mut root = element(Kind::Panel, "Half", &[("width", "50%"), ("height", "50%"), ("padding", "10px")]);
    root.children = vec![element(Kind::Panel, "Quarter", &[("width", "50%"), ("height", "20px")])];
    let all = layout(&root, &[], [800.0, 600.0], 1.0, &Monospace);
    let (half, quarter) = (placed(&all, "Half").rect, placed(&all, "Quarter").rect);
    assert!(half.w > 399.0 && half.w < 401.0);
    assert!(quarter.w < half.w / 2.0 && quarter.w > half.w / 2.0 - 11.0, "a share of the parent's inner width, inside its padding");
    assert!(inside(quarter, half));
}

#[test]
fn text_wraps_in_a_narrow_column_and_a_bigger_scale_makes_everything_bigger() {
    let mut text = element(Kind::Text, "Words", &[]);
    text.text = "a sentence long enough to wrap".to_owned();
    let mut wide = element(Kind::Column, "Wide", &[("width", "600px")]);
    wide.children = vec![text.clone()];
    let mut narrow = element(Kind::Column, "Narrow", &[("width", "100px")]);
    narrow.children = vec![text];
    let wide_text = layout(&wide, &[], [800.0, 600.0], 1.0, &Monospace);
    let narrow_text = layout(&narrow, &[], [800.0, 600.0], 1.0, &Monospace);
    let (w, n) = (placed(&wide_text, "Words").rect, placed(&narrow_text, "Words").rect);
    assert!(n.h > w.h * 2.0, "wrapped onto more lines: {} against {}", n.h, w.h);
    assert!(n.w <= 100.0 + 0.01, "inside the column");

    let small = layout(&wide, &[], [800.0, 600.0], 1.0, &Monospace);
    let big = layout(&wide, &[], [800.0, 600.0], 2.0, &Monospace);
    assert!(placed(&big, "Wide").rect.w > placed(&small, "Wide").rect.w * 1.9, "fixed sizes scale");
    assert!(placed(&big, "Words").style.font_size > placed(&small, "Words").style.font_size, "so do fonts");
}

#[test]
fn a_list_cuts_off_entries_past_its_bottom() {
    let mut list = element(Kind::List, "Scores", &[("height", "100px"), ("width", "200px")]);
    list.children = (0..10).map(|i| element(Kind::Panel, &format!("Entry {i}"), &[("height", "30px")])).collect();
    let all = layout(&list, &[], [800.0, 600.0], 1.0, &Monospace);
    let box_rect = placed(&all, "Scores").rect;
    let last = placed(&all, "Entry 9");
    assert!(last.rect.y > box_rect.bottom(), "the last entry lies below the list");
    assert!(last.clip.h == 0.0, "and none of it shows");
    assert!(placed(&all, "Entry 0").clip.h > 0.0);
}

#[test]
fn every_listed_property_starts_from_a_value_it_takes() {
    for (property, value) in PROPERTIES {
        assert!(Style::defaults(Kind::Panel).apply(property, value).is_ok(), "{property}: {value}");
    }
    // And the list has every property the styles read: an unknown name says so.
    assert!(Style::defaults(Kind::Panel).apply("float", "left").is_err());
}

#[test]
fn a_part_takes_its_place_once_per_use_with_its_names_kept_apart() {
    // A character card: a panel with a name and a health bar, its own style file.
    let mut card_root = element(Kind::Panel, "Card", &[("width", "200px")]);
    let mut name = element(Kind::Text, "Name", &[]);
    name.text = "Hero".to_owned();
    card_root.children = vec![name, element(Kind::Progress, "Health", &[])];
    let card = Layout { styles: vec!["ui/card.bstyle".to_owned()], root: card_root, ..Layout::starter() };
    // A display using it twice, the second one wider.
    let mut left = element(Kind::Part, "Left", &[]);
    left.layout = "ui/card.bui".to_owned();
    let mut right = element(Kind::Part, "Right", &[("width", "300px")]);
    right.layout = "ui/card.bui".to_owned();
    let mut root = element(Kind::Row, "Display", &[]);
    root.children = vec![left, right];
    let display = Layout { root, ..Layout::starter() };
    display.validate().unwrap();

    let mut load = |path: &str| if path == "ui/card.bui" { Ok(card.clone()) } else { Err(format!("{path} is not there")) };
    let expanded = expand(&display, &mut load).unwrap();
    let names: Vec<&str> = expanded.root.walk().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Display", "Left", "Left/Name", "Left/Health", "Right", "Right/Name", "Right/Health"]);
    assert!(expanded.root.walk().iter().all(|e| e.kind != Kind::Part), "no part is left in place");
    assert_eq!(expanded.root.children[0].style["width"], "200px", "the part's own size");
    assert_eq!(expanded.root.children[1].style["width"], "300px", "the bigger layout's style wins");
    assert_eq!(expanded.styles, ["ui/card.bstyle"], "the part's style files come along, once");

    // A part inside itself, or a file that is not there, says so.
    let mut selfish = Element::new(Kind::Part);
    selfish.layout = "ui/loop.bui".to_owned();
    let looping = Layout { root: selfish.clone(), ..Layout::starter() };
    let mut load_loop = |_: &str| Ok(looping.clone());
    assert!(expand(&looping, &mut load_loop).unwrap_err().contains("inside itself"));
    let mut missing = element(Kind::Part, "Gone", &[]);
    missing.layout = "ui/gone.bui".to_owned();
    let mut load_none = |path: &str| Err::<Layout, _>(format!("{path} is not there"));
    assert!(expand(&Layout { root: missing, ..Layout::starter() }, &mut load_none).is_err());
    let mut no_file = Element::new(Kind::Part);
    no_file.name = "Empty".to_owned();
    assert!(Layout { root: no_file, ..Layout::starter() }.validate().is_err(), "a part names its file");
}

#[test]
fn controls_and_boxes_with_a_background_take_the_pointer_and_the_style_can_say_otherwise() {
    let blocks = |kind: Kind, style: &[(&str, &str)], on_click: &str| {
        let mut e = element(kind, "E", style);
        e.on_click = on_click.to_owned();
        blocks_pointer(&e, &Style::of(&e, &[]))
    };
    assert!(blocks(Kind::Button, &[], ""), "a control takes it");
    assert!(blocks(Kind::Panel, &[("background", "#00000080")], ""), "a box with a background takes it");
    assert!(blocks(Kind::Image, &[], "open"), "anything with On Click takes it");
    assert!(!blocks(Kind::Panel, &[], ""), "an empty layout box lets it through");
    assert!(!blocks(Kind::Text, &[], ""), "text lets it through");
    assert!(!blocks(Kind::Panel, &[("background", "#000000"), ("pointer", "pass")], ""), "the style lets it through");
    assert!(blocks(Kind::Text, &[("pointer", "block")], ""), "the style takes it");
}

#[test]
fn a_list_scrolls_by_its_value_no_further_than_what_it_holds() {
    let mut list = element(Kind::List, "Scores", &[("height", "100px"), ("width", "200px")]);
    list.children = (0..10).map(|i| element(Kind::Panel, &format!("Entry {i}"), &[("height", "30px")])).collect();
    let at = |list: &Element| {
        let all = layout(list, &[], [800.0, 600.0], 1.0, &Monospace);
        (placed(&all, "Entry 0").rect.y, placed(&all, "Scores").scroll)
    };
    let (top, scroll) = at(&list);
    let [offset, most] = scroll.expect("it holds more than it shows");
    assert_eq!(offset, 0.0);
    assert!(most > 200.0, "ten entries of 30 and their gaps, in 100");
    list.value = 50.0;
    let (moved, _) = at(&list);
    assert!((top - moved - 50.0).abs() < 0.01, "scrolled up by 50");
    list.value = 10_000.0;
    let (_, scroll) = at(&list);
    assert_eq!(scroll.unwrap()[0], most, "no further than the end");
}

#[test]
fn a_part_shows_the_texts_its_use_gives_to_the_names_inside_it() {
    let mut card_root = element(Kind::Panel, "Card", &[]);
    let mut name = element(Kind::Text, "Name", &[]);
    name.text = "Hero".to_owned();
    card_root.children = vec![name];
    let card = Layout { root: card_root, ..Layout::starter() };
    let mut left = element(Kind::Part, "Left", &[]);
    left.layout = "card.bui".to_owned();
    let mut right = left.clone();
    right.name = "Right".to_owned();
    right.texts.insert("Name".to_owned(), "Rogue".to_owned());
    let mut root = element(Kind::Row, "Display", &[]);
    root.children = vec![left, right.clone()];
    let display = Layout { root, ..Layout::starter() };
    display.validate().unwrap();

    let mut load = |_: &str| Ok(card.clone());
    let expanded = expand(&display, &mut load).unwrap();
    let text = |name: &str| expanded.root.walk().into_iter().find(|e| e.name == name).map(|e| e.text.clone()).unwrap();
    assert_eq!((text("Left/Name"), text("Right/Name")), ("Hero".to_owned(), "Rogue".to_owned()), "each use its own");

    // A name that is not inside the part says so; texts belong to parts only.
    let mut wrong = display.clone();
    wrong.root.children[1].texts.insert("Title".to_owned(), "?".to_owned());
    assert!(expand(&wrong, &mut load).unwrap_err().contains("Title"));
    let mut text_only = display.clone();
    text_only.root.texts.insert("Name".to_owned(), "x".to_owned());
    assert!(text_only.validate().is_err());
}

/// What this crate writes back after reading `path` (a layout or style file), or `refused` when it
/// does not read it. `None` for files of other kinds.
fn rewrite(path: &std::path::Path) -> Option<String> {
    let refused = || "refused\n".to_owned();
    let text = match path.extension().and_then(|e| e.to_str())? {
        "bui" => Layout::load(path).map(|l| l.to_text()).unwrap_or_else(|_| refused()),
        "bstyle" => StyleSheet::load(path).map(|s| s.to_text()).unwrap_or_else(|_| refused()),
        _ => return None,
    };
    Some(text)
}

fn files_below(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "expected") {
                files_below(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

/// Every interface file of the examples and of `tests/files` keeps reading and writing back as
/// `tests/files/expected/` says, which this test writes when `BAYLEAF_BLESS=1` is set.
#[test]
fn the_shared_interface_files_rewrite_as_the_expected_files_say() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let expected_dir = root.join("tests").join("files").join("expected");
    let bless = std::env::var_os("BAYLEAF_BLESS").is_some_and(|v| v == "1");
    let mut inputs = Vec::new();
    files_below(&root.join("examples"), &mut inputs);
    files_below(&root.join("tests").join("files"), &mut inputs);
    let mut checked = 0;
    for input in inputs {
        let Some(written) = rewrite(&input) else { continue };
        let relative = input.strip_prefix(&root).unwrap_or(&input).components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>();
        let name = relative.iter().skip_while(|c| *c == "tests" || *c == "files").cloned().collect::<Vec<_>>().join("__");
        let expected_path = expected_dir.join(&name);
        if bless {
            std::fs::create_dir_all(&expected_dir).unwrap();
            std::fs::write(&expected_path, &written).unwrap();
        }
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_default().replace("\r\n", "\n");
        assert_eq!(written, expected, "{} rewrites differently from {}", input.display(), expected_path.display());
        checked += 1;
    }
    assert!(checked > 10, "only {checked} shared interface files were found");
}

#[test]
fn wrapped_text_in_a_fixed_size_box_keeps_the_height_of_its_lines() {
    let text = |name: &str, words: &str, size: &str| {
        let mut e = element(Kind::Text, name, &[("fontSize", size)]);
        e.text = words.to_owned();
        e
    };
    let tall_enough = |all: &[Placed<'_>], name: &str| {
        let p = placed(all, name);
        let needs = Monospace.text(&p.element.text, &p.style, Some(p.rect.w))[1];
        assert!(p.rect.h >= needs - 0.01, "{name} is as tall as its lines at its width: {} against {needs}", p.rect.h);
    };
    // A small sign: a title that wraps over a line of text, in a box too short for both.
    let mut sign = element(Kind::Column, "Sign", &[("width", "120px"), ("height", "70px"), ("padding", "6px")]);
    sign.children = vec![text("Title", "The old lighthouse keeper", "20px"), text("Body", "Closed until spring", "12px")];
    let all = layout(&sign, &[], [800.0, 600.0], 1.0, &Monospace);
    tall_enough(&all, "Title");
    assert!(placed(&all, "Title").rect.bottom() <= placed(&all, "Body").rect.y + 0.01, "the title stays above the text under it");

    // A row whose text wraps once the row is too narrow for it on one line.
    let mut row = element(Kind::Row, "Row", &[("width", "120px")]);
    row.children = vec![element(Kind::Image, "Icon", &[]), text("Label", "a label too long for the room", "12px"), text("After", "x", "12px")];
    let mut column = element(Kind::Column, "Card", &[("width", "120px")]);
    column.children = vec![row, text("Under", "under", "12px")];
    let all = layout(&column, &[], [800.0, 600.0], 1.0, &Monospace);
    tall_enough(&all, "Label");
    assert!(placed(&all, "Label").rect.bottom() <= placed(&all, "Under").rect.y + 0.01, "the row is as tall as its wrapped text");
}

#[test]
fn an_image_cut_in_nine_keeps_its_corners_stretches_the_rest_and_shrinks_borders_wider_than_the_box() {
    let rect = Rect { x: 10.0, y: 20.0, w: 200.0, h: 100.0 };
    let parts = nine_slices(rect, [32.0, 32.0], [8.0; 4], [16.0; 4]);
    assert_eq!(parts.len(), 9);
    let (corner, shows) = parts[0];
    assert_eq!((corner.w, corner.h), (16.0, 16.0), "a corner is drawn its size however big the box is");
    assert_eq!((shows.w, shows.h), (0.25, 0.25), "and shows the image's corner, 8 of its 32 pixels");
    let (middle, shows) = parts[4];
    assert!(middle.w > 100.0 && shows.w == 0.5, "the middle stretches: {middle:?} {shows:?}");
    let covered: f32 = parts.iter().map(|(r, _)| r.w * r.h).sum();
    assert!((covered - rect.w * rect.h).abs() < 1e-3, "the parts fill the box without overlap");
    // Drawn borders wider than the box shrink alike, leaving no middle column.
    let narrow = nine_slices(Rect { w: 20.0, ..rect }, [32.0, 32.0], [8.0; 4], [16.0; 4]);
    assert!(narrow.iter().all(|(r, _)| r.w <= 10.0 + 1e-4), "{narrow:?}");
    assert_eq!(narrow.len(), 6, "two columns of three");
    assert_eq!(nine_slices(rect, [32.0, 32.0], [0.0; 4], [0.0; 4]), [(rect, Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 })], "no slices: the image whole");

    // The style property reads as padding does, and the layout scales how wide it is drawn.
    let mut image = element(Kind::Image, "Frame", &[("slices", "8px 4px"), ("width", "100px"), ("height", "50px")]);
    image.image = "frame.png".to_owned();
    let all = layout(&image, &[], [800.0, 600.0], 2.0, &Monospace);
    let style = &placed(&all, "Frame").style;
    assert_eq!((style.slices, style.slice_size), ([8.0, 4.0, 8.0, 4.0], [16.0, 8.0, 16.0, 8.0]), "image pixels kept, drawn size scaled");
    assert!(crate::style::check_property("slices", "-1px").is_err() && crate::style::check_property("slices", "1px 2px 3px").is_err());
}

#[test]
fn a_layout_or_style_using_slices_is_written_as_version_3_and_older_ones_keep_theirs() {
    let mut layout = Layout::starter();
    layout.version = 1;
    assert!(layout.to_text().contains("\"version\": 1"), "nothing new in it");
    layout.root.children[1].style.insert("slices".to_owned(), "6px".to_owned());
    let written = Layout::from_text(&layout.to_text()).unwrap();
    assert_eq!(written.version, 3, "an editor that cannot cut images says the file is newer");
    let mut sheet: StyleSheet =
        serde_json::from_str(r#"{"format": "bayleaf.style", "version": 2, "rules": [{"kind": "image", "set": {"slices": "4px"}}]}"#).unwrap();
    assert!(sheet.validate().is_ok());
    assert_eq!(StyleSheet::from_text(&sheet.to_text()).unwrap().version, 3);
    sheet.rules.clear();
    assert_eq!(StyleSheet::from_text(&sheet.to_text()).unwrap().version, 2);
}

#[test]
fn a_stick_leans_toward_the_finger_up_to_its_edge_with_a_still_middle() {
    let rect = Rect { x: 100.0, y: 200.0, w: 100.0, h: 100.0 };
    let middle = [150.0, 250.0];
    assert_eq!(stick_value(rect, middle), [0.0, 0.0]);
    assert_eq!(stick_value(rect, [153.0, 252.0]), [0.0, 0.0], "inside the dead zone");
    let right = stick_value(rect, [190.0, 250.0]);
    assert!(right[0] > 0.0 && right[0] < 1.0 && right[1] == 0.0, "partly right: {right:?}");
    let up = stick_value(rect, [150.0, 210.0]);
    assert!(up[1] > 0.0 && up[0] == 0.0, "y is up, the screen's down is negative: {up:?}");
    let far = stick_value(rect, [400.0, -100.0]);
    assert!((far[0].hypot(far[1]) - 1.0).abs() < 1e-5, "beyond the edge, leaning fully and no further: {far:?}");
    assert!(far[0] > 0.0 && far[1] > 0.0);
    let nearer = stick_value(rect, [180.0, 250.0]);
    assert!(nearer[0] < right[0], "farther from the middle leans more");
    assert_eq!(stick_value(Rect { w: 0.0, ..rect }, [400.0, 0.0]), [0.0, 0.0], "no room, no lean");
    assert_eq!(stick_value(rect, [f32::NAN, 0.0]), [0.0, 0.0]);
}

#[test]
fn on_screen_controls_are_written_as_version_4_and_only_they_say_when_they_show() {
    let mut layout = Layout::starter();
    layout.version = 3;
    assert!(layout.to_text().contains("\"version\": 3"), "nothing new in it");
    let mut stick = Element::new(Kind::Stick);
    stick.name = "Move".to_owned();
    let mut jump = Element::new(Kind::ScreenButton);
    jump.name = "Jump".to_owned();
    jump.shown = Shown::Always;
    layout.root.children.extend([stick, jump]);
    let text = layout.to_text();
    let written = Layout::from_text(&text).unwrap();
    assert_eq!(written.version, 4, "an editor without on-screen controls says the file is newer");
    assert_eq!(written.find("Jump").map(|e| e.shown), Some(Shown::Always));
    assert_eq!(written.find("Move").map(|e| e.shown), Some(Shown::Touch), "on touch devices unless it says");
    assert!(!text.contains("\"shown\": \"touch\""), "the usual is not written");
    assert!(Kind::Stick.is_control() && Kind::ScreenButton.is_control(), "keyboard-reachable");
    // Version 3 files, without them, still read.
    let mut old = Layout::starter();
    old.version = 3;
    assert!(Layout::from_text(&old.to_text()).is_ok());
    // Only an on-screen control says when it shows.
    layout.root.children[1].shown = Shown::Always;
    assert!(layout.validate().is_err());
}

#[test]
fn a_style_picking_an_on_screen_control_is_written_as_version_4() {
    let sheet: StyleSheet =
        serde_json::from_str(r#"{"format": "bayleaf.style", "version": 3, "rules": [{"kind": "stick", "set": {"width": "120px"}}]}"#).unwrap();
    assert!(sheet.validate().is_ok());
    assert_eq!(StyleSheet::from_text(&sheet.to_text()).unwrap().version, 4);
}

#[test]
fn a_style_chooses_a_font_file_its_weight_and_slant() {
    let sheet = StyleSheet::from_text(
        r#"{"format": "bayleaf.style", "version": 5, "rules": [{"kind": "text", "set": {"fontFamily": "fonts\\Title.TTF", "fontWeight": "bold", "italic": "true"}}, {"name": "Plain", "set": {"fontFamily": "default", "fontWeight": "300"}}]}"#,
    )
    .unwrap();
    let mut title = Element::new(Kind::Text);
    title.name = "Title".to_owned();
    let style = Style::of(&title, std::slice::from_ref(&sheet));
    assert_eq!((style.font_family.as_str(), style.font_weight, style.italic), ("fonts/Title.TTF", 700, true));
    let mut plain = Element::new(Kind::Text);
    plain.name = "Plain".to_owned();
    let style = Style::of(&plain, std::slice::from_ref(&sheet));
    assert_eq!((style.font_family.as_str(), style.font_weight), ("", 300), "default is the game's font");
    for (property, value) in
        [("fontFamily", "../outside.ttf"), ("fontFamily", "C:/Windows/Fonts/arial.ttf"), ("fontFamily", "title.png"), ("fontWeight", "950"), ("italic", "yes")]
    {
        assert!(Style::defaults(Kind::Text).apply(property, value).is_err(), "{property}: {value}");
    }
}

#[test]
fn choosing_a_font_writes_version_5_and_older_files_still_read() {
    let older: StyleSheet =
        serde_json::from_str(r#"{"format": "bayleaf.style", "version": 4, "rules": [{"kind": "text", "set": {"fontSize": "20px"}}]}"#).unwrap();
    assert_eq!(StyleSheet::from_text(&older.to_text()).unwrap().version, 4, "nothing new in it");
    let mut sheet = older.clone();
    sheet.rules[0].set.insert("fontFamily".to_owned(), "fonts/Title.ttf".to_owned());
    assert_eq!(StyleSheet::from_text(&sheet.to_text()).unwrap().version, 5, "an editor without fonts says the file is newer");
    let mut layout = Layout::starter();
    layout.version = 4;
    let mut text = Element::new(Kind::Text);
    text.style.insert("italic".to_owned(), "true".to_owned());
    layout.root.children.push(text);
    assert_eq!(Layout::from_text(&layout.to_text()).unwrap().version, 5);
}

/// A counted text's bind names its key and the game value that counts it; a bind with either part
/// empty, too long or with a second mark is refused when the layout is checked.
#[test]
fn a_counted_text_bind_names_its_key_and_the_value_that_counts_it() {
    assert_eq!(bind_target("text:apples#apples"), Some((BindScope::Text, "apples#apples")));
    assert_eq!(text_bind("apples#picked"), ("apples", Some("picked")));
    assert_eq!(text_bind("menu.start"), ("menu.start", None), "a text without a count");
    let long = "v".repeat(65);
    for bad in ["text:apples#", "text:#apples", "text:apples#a#b", "text:apples#\u{7}", &format!("text:apples#{long}")] {
        let mut layout = Layout::starter();
        layout.root.children[0].bind = bad.to_owned();
        assert!(layout.validate().unwrap_err().contains("bind"), "{bad:?} is refused");
    }
    let mut layout = Layout::starter();
    layout.root.children[0].bind = "text:apples#apples".to_owned();
    assert!(layout.validate().is_ok());
}

#[test]
fn a_mirrored_layout_starts_rows_on_the_right_and_keeps_every_box_on_screen() {
    let mut root = element(Kind::Row, "Bar", &[("width", "200px"), ("height", "40px"), ("padding", "0px 0px 0px 20px"), ("gap", "10px")]);
    root.children.push(element(Kind::Panel, "First", &[("width", "50px")]));
    root.children.push(element(Kind::Panel, "Second", &[("width", "30px")]));
    let mut all = layout(&root, &[], [300.0, 100.0], 1.0, &Monospace);
    let (first, second) = (placed(&all, "First").rect, placed(&all, "Second").rect);
    assert!(first.x < second.x, "left to right at first");
    mirror(&mut all, 300.0);
    let (bar, first_now, second_now) = (placed(&all, "Bar").rect, placed(&all, "First").rect, placed(&all, "Second").rect);
    assert!(first_now.x > second_now.x, "the first box is on the right");
    assert!(bar.right() - first_now.right() > first_now.x - second_now.right(), "the start padding is on the right now");
    assert!(all.iter().all(|p| inside(p.rect, Rect { x: 0.0, y: 0.0, w: 300.0, h: 100.0 })), "all still on screen");
    assert_eq!((first_now.w, second_now.w), (first.w, second.w), "sizes stay");
    let style = &placed(&all, "Bar").style;
    assert!(style.padding[1] > style.padding[3], "and drawing insets it on the right");
}

/// A pointing image marked `mirrorInRtl` is drawn as in a mirror: its parts change sides and each
/// reads its picture from the other edge, so the picture's left border is drawn on the right.
#[test]
fn a_pointing_image_mirrors_its_parts_and_the_style_writes_version_6() {
    let rect = Rect { x: 10.0, y: 20.0, w: 200.0, h: 100.0 };
    let plain = nine_slices(rect, [32.0, 32.0], [8.0, 4.0, 8.0, 12.0], [16.0, 8.0, 16.0, 24.0]);
    let mut mirrored = plain.clone();
    mirror_slices(&mut mirrored, rect);
    for ((place, shows), (turned, read)) in plain.iter().zip(&mirrored) {
        assert_eq!(turned.w, place.w, "each part keeps its size");
        assert!(((turned.x - rect.x) - (rect.right() - place.right())).abs() < 1e-4, "on the other side: {place:?} {turned:?}");
        assert!(read.w < 0.0 && (read.x + read.w - shows.x).abs() < 1e-6, "read from its other edge: {shows:?} {read:?}");
    }
    // The picture's left border (12 pixels, drawn 24 wide) now lies along the right edge.
    let left_border = mirrored.iter().find(|(_, read)| read.x + read.w == 0.0).unwrap().0;
    assert!((left_border.right() - rect.right()).abs() < 1e-4 && left_border.w == 24.0, "{left_border:?}");
    let covered: f32 = mirrored.iter().map(|(r, _)| r.w * r.h).sum();
    assert!((covered - rect.w * rect.h).abs() < 1e-3, "the parts still fill the box");

    assert!(Style::defaults(Kind::Image).apply("mirrorInRtl", "true").is_ok());
    assert!(Style::defaults(Kind::Image).apply("mirrorInRtl", "yes").is_err());
    let mut sheet: StyleSheet =
        serde_json::from_str(r#"{"format": "bayleaf.style", "version": 5, "rules": [{"class": "arrow", "set": {"width": "20px"}}]}"#).unwrap();
    assert_eq!(StyleSheet::from_text(&sheet.to_text()).unwrap().version, 5, "nothing new in it");
    sheet.rules[0].set.insert("mirrorInRtl".to_owned(), "true".to_owned());
    assert_eq!(StyleSheet::from_text(&sheet.to_text()).unwrap().version, 6, "an editor without it says the file is newer");
    let mut layout = Layout::starter();
    layout.version = 5;
    let mut arrow = Element::new(Kind::Image);
    arrow.style.insert("mirrorInRtl".to_owned(), "true".to_owned());
    layout.root.children.push(arrow);
    assert_eq!(Layout::from_text(&layout.to_text()).unwrap().version, 6);
}

/// Twelve slots in a grid of four columns: three rows of four, read left to right, then down.
fn inventory(slots: usize, panel: &[(&str, &str)]) -> Element {
    let mut grid = element(Kind::Panel, "Slots", panel);
    grid.children = (0..slots).map(|i| element(Kind::Button, &format!("Slot{i}"), &[])).collect();
    grid
}

#[test]
fn a_grid_of_four_columns_lays_twelve_slots_in_three_rows_of_four() {
    let root = inventory(12, &[("width", "400px"), ("columns", "4"), ("gap", "8px"), ("lineGap", "4px")]);
    let all = layout(&root, &[], [800.0, 600.0], 1.0, &Monospace);
    let grid = placed(&all, "Slots").rect;
    let slots: Vec<Rect> = (0..12).map(|i| placed(&all, &format!("Slot{i}")).rect).collect();
    let mut rows: Vec<f32> = slots.iter().map(|r| r.y).collect();
    rows.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    assert_eq!(rows.len(), 3, "three rows: {rows:?}");
    for row in slots.chunks(4) {
        assert!(row.windows(2).all(|p| p[1].x > p[0].right() && (p[1].y - p[0].y).abs() < 0.01), "each row reads left to right");
        assert!(row.windows(2).all(|p| (p[1].w - p[0].w).abs() < 0.01), "the columns are as wide as one another");
    }
    assert!(slots[4].y >= slots[0].bottom() && (slots[4].x - slots[0].x).abs() < 0.01, "the fifth slot starts the second row under the first");
    assert!(slots.iter().all(|s| inside(*s, grid)), "every slot is inside the grid");
    assert!(slots[3].right() > grid.right() - 1.0, "four columns fill the grid's width");
    assert!(grid.h >= slots[11].bottom() - grid.y - 0.01, "the grid is as tall as its rows");

    // More slots than fit make more rows, with nothing else to change.
    let more = inventory(14, &[("width", "400px"), ("columns", "4")]);
    let all = layout(&more, &[], [800.0, 600.0], 1.0, &Monospace);
    assert!(placed(&all, "Slot13").rect.y > placed(&all, "Slot11").rect.y, "a fourth row");
    assert!(placed(&all, "Slots").rect.h > grid.h, "and a taller grid");
}

#[test]
fn a_wrapping_row_moves_what_does_not_fit_to_the_next_line() {
    let mut row = element(Kind::Row, "Tags", &[("width", "100px"), ("wrap", "true"), ("gap", "5px"), ("lineGap", "3px")]);
    row.children = (0..5).map(|i| element(Kind::Panel, &format!("Tag{i}"), &[("width", "30px"), ("height", "20px")])).collect();
    let all = layout(&row, &[], [800.0, 600.0], 1.0, &Monospace);
    let tags: Vec<Rect> = (0..5).map(|i| placed(&all, &format!("Tag{i}")).rect).collect();
    let tags_box = placed(&all, "Tags").rect;
    assert!((tags[2].y - tags[0].y).abs() < 0.01, "three fit on the first line");
    assert!(tags[3].y >= tags[0].bottom() && (tags[3].x - tags[0].x).abs() < 0.01, "the fourth starts the next line under the first");
    assert!(tags.iter().all(|t| inside(*t, tags_box)), "every one stays inside the row");
    assert!(tags_box.h >= tags[4].bottom() - tags_box.y - 0.01, "the row is as tall as its lines");

    // Without wrapping, they stay on one line and run past the box.
    row.style.remove("wrap");
    let all = layout(&row, &[], [800.0, 600.0], 1.0, &Monospace);
    let (first, last) = (placed(&all, "Tag0").rect, placed(&all, "Tag4").rect);
    assert!((first.y - last.y).abs() < 0.01 && last.right() > placed(&all, "Tags").rect.right(), "one line, past its end");
}

#[test]
fn an_overlay_lies_over_its_parent_and_its_siblings_without_moving_them() {
    let mut screen = element(Kind::Panel, "Screen", &[("width", "100%"), ("height", "100%"), ("padding", "10px")]);
    let hud = element(Kind::Panel, "Hud", &[("height", "80px"), ("background", "#000000ff")]);
    let menu = element(Kind::Panel, "Menu", &[("position", "overlay"), ("anchor", "center"), ("width", "50%"), ("height", "200px")]);
    screen.children = vec![menu.clone(), hud.clone()];
    let all = layout(&screen, &[], [800.0, 600.0], 1.0, &Monospace);
    let index = |name: &str| all.iter().position(|p| p.element.name == name).unwrap_or(usize::MAX);
    let (screen_box, hud_box, menu_box) = (placed(&all, "Screen").rect, placed(&all, "Hud").rect, placed(&all, "Menu").rect);
    assert!(inside(menu_box, screen_box), "the menu is inside the screen");
    let middle = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (mx, my) = middle(menu_box);
    assert!((mx - 400.0).abs() < 0.5 && (my - 300.0).abs() < 0.5, "anchored at the middle: {mx}, {my}");
    assert!(index("Menu") > index("Hud"), "drawn after the HUD, though written before it, so it lies over it");
    let alone = Element { children: vec![hud], ..screen.clone() };
    let all_alone = layout(&alone, &[], [800.0, 600.0], 1.0, &Monospace);
    assert_eq!(placed(&all_alone, "Hud").rect, hud_box, "the HUD keeps its place: the overlay takes no room in the flow");

    // An offset moves it from its anchor; a lower layer draws it under its siblings.
    screen.children[0].style.insert("anchor".to_owned(), "topLeft".to_owned());
    screen.children[0].style.insert("offset".to_owned(), "20px 30px".to_owned());
    screen.children[0].style.insert("layer".to_owned(), "-1".to_owned());
    let all = layout(&screen, &[], [800.0, 600.0], 1.0, &Monospace);
    let menu_box = placed(&all, "Menu").rect;
    assert!((menu_box.x - 30.0).abs() < 0.01 && (menu_box.y - 40.0).abs() < 0.01, "its offset from the top left of the inner box");
    let index = |name: &str| all.iter().position(|p| p.element.name == name).unwrap_or(usize::MAX);
    assert!(index("Menu") < index("Hud"), "a lower layer draws first, under the HUD");
}

#[test]
fn an_aspect_ratio_keeps_width_over_height_as_the_box_changes() {
    let mut column = element(Kind::Column, "Screen", &[("width", "100%"), ("height", "100%"), ("alignItems", "start")]);
    let mut preview = element(Kind::Image, "Preview", &[("width", "50%"), ("aspectRatio", "1")]);
    preview.image = "ui/preview.png".to_owned();
    let wide = element(Kind::Panel, "Wide", &[("aspectRatio", "16/9"), ("alignSelf", "stretch")]);
    column.children = vec![preview, wide];
    let mut widths = Vec::new();
    for screen in [[400.0, 900.0], [800.0, 900.0]] {
        let all = layout(&column, &[], screen, 1.0, &Monospace);
        let (preview, wide) = (placed(&all, "Preview").rect, placed(&all, "Wide").rect);
        assert!((preview.w - preview.h).abs() < 0.01, "1:1 at {screen:?}: {preview:?}");
        assert!((wide.w / wide.h - 16.0 / 9.0).abs() < 0.01 && (wide.w - screen[0]).abs() < 0.01, "16:9 across the column at {screen:?}");
        widths.push(preview.w);
    }
    assert!(widths[1] > widths[0], "the box changed size with the screen");

    // In a row, a growing slot's height follows the width it grows to; set only the height and the
    // width follows it.
    let mut row = element(Kind::Row, "Bar", &[("width", "300px")]);
    row.children = vec![
        element(Kind::Panel, "Grows", &[("grow", "1"), ("aspectRatio", "2")]),
        element(Kind::Panel, "Tall", &[("height", "40px"), ("aspectRatio", "0.5")]),
    ];
    let all = layout(&row, &[], [800.0, 600.0], 1.0, &Monospace);
    let (grows, tall) = (placed(&all, "Grows").rect, placed(&all, "Tall").rect);
    assert!((grows.w / grows.h - 2.0).abs() < 0.01 && grows.w > 200.0, "grown, and half as tall: {grows:?}");
    assert!((tall.w - 20.0).abs() < 0.01 && (tall.h - 40.0).abs() < 0.01, "its width from its height: {tall:?}");
}

/// Text whose width `maxWidth` (or `minWidth`) changes wraps at the width it ends up with, and its box
/// is as tall as its lines are there: in the flow and lying over its parent, with the limit in `px`
/// or `%`. It was measured at the width before the limit, a line short (or long).
#[test]
fn text_limited_by_max_or_min_width_is_as_tall_as_its_lines_at_that_width() {
    let line = "The sergeant waits by the door. He says the clock stopped at noon and nobody has touched it since.";
    let needed = |p: &Placed<'_>| {
        let border = p.style.border_width * 2.0;
        let inner = p.rect.w - p.style.padding[1] - p.style.padding[3] - border;
        Monospace.text(&p.element.text, &p.style, Some(inner))[1] + p.style.padding[0] + p.style.padding[2] + border
    };
    let limits: [&[(&str, &str)]; 5] = [
        &[("width", "80%"), ("maxWidth", "200px")],
        &[("maxWidth", "200px")],
        &[("maxWidth", "25%")],
        &[("width", "80%"), ("maxWidth", "30%")],
        &[("width", "100px"), ("minWidth", "300px")],
    ];
    for limit in limits {
        for overlay in [false, true] {
            let mut screen = element(Kind::Column, "Screen", &[("width", "100%"), ("height", "100%"), ("alignItems", "center")]);
            let mut style = vec![("padding", "6px"), ("borderWidth", "2px")];
            style.extend_from_slice(limit);
            if overlay {
                style.extend([("position", "overlay"), ("anchor", "bottom")]);
            }
            let mut message = element(Kind::Text, "Message", &style);
            message.text = line.to_owned();
            screen.children.push(message);
            let all = layout(&screen, &[], [800.0, 600.0], 1.0, &Monospace);
            let shown = placed(&all, "Message");
            assert!(needed(shown) > 18.0 * 1.25 * 2.0, "{limit:?}: the text takes several lines");
            assert!((shown.rect.h - needed(shown)).abs() < 0.01, "{limit:?}, overlay {overlay}: {:?} is as tall as its lines, {}", shown.rect, needed(shown));
        }
    }
}

/// `aspectRatio: image` keeps an image element's own proportions whatever width it is given; on
/// an element without a picture it is `auto`.
#[test]
fn an_aspect_ratio_of_image_keeps_the_picture_s_own_proportions() {
    // Monospace's images are 64 by 32: twice as wide as high.
    let mut column = element(Kind::Column, "Screen", &[("width", "100%"), ("height", "100%"), ("alignItems", "start")]);
    let mut picture = element(Kind::Image, "Picture", &[("width", "50%"), ("aspectRatio", "image")]);
    picture.image = "ui/portrait.png".to_owned();
    let mut tall = element(Kind::Image, "Tall", &[("height", "90px"), ("aspectRatio", "image")]);
    tall.image = "ui/portrait.png".to_owned();
    let mut plain = element(Kind::Text, "Plain", &[("width", "100px"), ("aspectRatio", "image")]);
    plain.text = "Hi".to_owned();
    column.children = vec![picture, tall, plain];
    for screen in [[400.0, 900.0], [1000.0, 900.0]] {
        let all = layout(&column, &[], screen, 1.0, &Monospace);
        let picture = placed(&all, "Picture").rect;
        assert!((picture.w - screen[0] / 2.0).abs() < 0.01, "its width is its own: {picture:?}");
        assert!((picture.w / picture.h - 2.0).abs() < 0.01, "and its height follows the picture's proportions: {picture:?}");
        let tall = placed(&all, "Tall").rect;
        assert!((tall.w - 180.0).abs() < 0.01 && (tall.h - 90.0).abs() < 0.01, "only the height set, the width follows it: {tall:?}");
        let plain = placed(&all, "Plain").rect;
        assert!(plain.h < 30.0, "no picture, no ratio: as tall as its text: {plain:?}");
    }
    assert!(check_property("aspectRatio", "image").is_ok());
    assert!(check_property("aspectRatio", "picture").is_err());
}

#[test]
fn a_mirrored_grid_starts_on_the_right_and_an_overlay_changes_sides() {
    let mut screen = element(Kind::Panel, "Screen", &[("width", "100%"), ("height", "100%")]);
    screen.children.push(inventory(8, &[("width", "200px"), ("columns", "4")]));
    screen.children.push(element(Kind::Panel, "Badge", &[("position", "overlay"), ("anchor", "topLeft"), ("width", "20px"), ("height", "20px")]));
    let mut all = layout(&screen, &[], [400.0, 300.0], 1.0, &Monospace);
    assert!(placed(&all, "Slot0").rect.x < placed(&all, "Slot1").rect.x, "left to right at first");
    mirror(&mut all, 400.0);
    let (first, second, fifth) = (placed(&all, "Slot0").rect, placed(&all, "Slot1").rect, placed(&all, "Slot4").rect);
    assert!(first.x > second.x, "the first slot is on the right");
    assert!((fifth.x - first.x).abs() < 0.01 && fifth.y > first.y, "the second row starts under the first slot, on the right");
    assert!(placed(&all, "Badge").rect.x > 300.0, "an overlay at the start sits at the right");
}

#[test]
fn arranging_past_one_line_writes_version_8_and_style_values_may_be_plain_numbers() {
    let old = Layout::starter();
    assert!(Layout::from_text(&old.to_text().replace("\"version\": 8", "\"version\": 7")).is_ok(), "a version 7 file still reads");
    let mut grid = Layout { version: 1, ..Layout::starter() };
    grid.root.style.insert("columns".to_owned(), "3".to_owned());
    assert!(grid.to_text().contains("\"version\": 8"), "a grid is written as version 8");
    let sheet = StyleSheet {
        version: 1,
        rules: vec![Rule { kind: None, class: Some("menu".to_owned()), name: None, set: [("position".to_owned(), "overlay".to_owned())].into() }],
        ..StyleSheet::new()
    };
    assert!(sheet.to_text().contains("\"version\": 8"), "a style setting an overlay is too");

    let numbers = r#"{"format": "bayleaf.interface", "version": 1, "root": {"kind": "panel", "style": {"grow": 1, "opacity": 0.5, "wrap": true}}}"#;
    let read = Layout::from_text(numbers).unwrap();
    assert_eq!(read.root.style.get("grow").map(String::as_str), Some("1"), "a number reads as the text it is written as");
    assert_eq!(read.root.style.get("wrap").map(String::as_str), Some("true"));
    assert!(read.to_text().contains("\"grow\": \"1\""), "and is written back as text");
    let listed = r#"{"format": "bayleaf.interface", "version": 1, "root": {"kind": "panel", "style": {"grow": [1]}}}"#;
    assert!(Layout::from_text(listed).is_err(), "a list is not a style value");
    for (property, value) in [
        ("columns", "65"),
        ("columns", "-1"),
        ("anchor", "middle"),
        ("offset", "10"),
        ("layer", "101"),
        ("aspectRatio", "0"),
        ("aspectRatio", "1/0"),
        ("position", "absolute"),
    ] {
        assert!(check_property(property, value).is_err(), "{property}: {value} is refused");
    }
}
