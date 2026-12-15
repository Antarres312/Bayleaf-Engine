//! Folder styles: a colour and a small corner badge the Project panel draws a folder with, so the
//! folders a team uses most stand out. They are kept in the project file (`folders`, project format
//! 21), keyed by the folder's path relative to the project folder, so everyone working on the
//! project sees the same. `project.folder.style` sets one; `asset.rename` carries a folder's style
//! (and those of the folders in it) to its new name, and `asset.delete` drops them. Changing a style
//! records no undo step, as project settings do not.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::project_cmds::{PROJECT_VERSION, ProjectFile, project_file_in};
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

/// Most folders a project keeps a style for.
pub const MAX_STYLED: usize = 10_000;
/// Longest folder path kept, in bytes.
const MAX_PATH: usize = 512;

/// A folder's colour, from the editor's palette; each theme has its own shade of each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderColor {
    /// The theme's own folder colour.
    #[default]
    Default,
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
    Grey,
}

impl FolderColor {
    /// Every colour, in the order menus list them.
    pub const ALL: [FolderColor; 10] = [
        FolderColor::Default,
        FolderColor::Red,
        FolderColor::Orange,
        FolderColor::Yellow,
        FolderColor::Green,
        FolderColor::Teal,
        FolderColor::Blue,
        FolderColor::Purple,
        FolderColor::Pink,
        FolderColor::Grey,
    ];

    /// As commands and the project file spell it.
    pub fn key(self) -> &'static str {
        match self {
            FolderColor::Default => "default",
            FolderColor::Red => "red",
            FolderColor::Orange => "orange",
            FolderColor::Yellow => "yellow",
            FolderColor::Green => "green",
            FolderColor::Teal => "teal",
            FolderColor::Blue => "blue",
            FolderColor::Purple => "purple",
            FolderColor::Pink => "pink",
            FolderColor::Grey => "grey",
        }
    }

    /// The name menus and screen readers give it (English; translated where shown).
    pub fn name(self) -> &'static str {
        match self {
            FolderColor::Default => "Default",
            FolderColor::Red => "Red",
            FolderColor::Orange => "Orange",
            FolderColor::Yellow => "Yellow",
            FolderColor::Green => "Green",
            FolderColor::Teal => "Teal",
            FolderColor::Blue => "Blue",
            FolderColor::Purple => "Purple",
            FolderColor::Pink => "Pink",
            FolderColor::Grey => "Grey",
        }
    }

    /// The colour spelled `key`, if there is one.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }
}

/// A small symbol in a folder's lower-right corner, drawn by the editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderBadge {
    #[default]
    None,
    Star,
    Heart,
    Flag,
    Lock,
    Tools,
    Image,
    Sound,
    Code,
    Scene,
    Warning,
    Check,
    Package,
}

impl FolderBadge {
    /// Every badge, in the order menus list them.
    pub const ALL: [FolderBadge; 13] = [
        FolderBadge::None,
        FolderBadge::Star,
        FolderBadge::Heart,
        FolderBadge::Flag,
        FolderBadge::Lock,
        FolderBadge::Tools,
        FolderBadge::Image,
        FolderBadge::Sound,
        FolderBadge::Code,
        FolderBadge::Scene,
        FolderBadge::Warning,
        FolderBadge::Check,
        FolderBadge::Package,
    ];

    /// As commands and the project file spell it.
    pub fn key(self) -> &'static str {
        match self {
            FolderBadge::None => "none",
            FolderBadge::Star => "star",
            FolderBadge::Heart => "heart",
            FolderBadge::Flag => "flag",
            FolderBadge::Lock => "lock",
            FolderBadge::Tools => "tools",
            FolderBadge::Image => "image",
            FolderBadge::Sound => "sound",
            FolderBadge::Code => "code",
            FolderBadge::Scene => "scene",
            FolderBadge::Warning => "warning",
            FolderBadge::Check => "check",
            FolderBadge::Package => "package",
        }
    }

    /// The name menus and screen readers give it (English; translated where shown).
    pub fn name(self) -> &'static str {
        match self {
            FolderBadge::None => "No Badge",
            FolderBadge::Star => "Star",
            FolderBadge::Heart => "Heart",
            FolderBadge::Flag => "Flag",
            FolderBadge::Lock => "Lock",
            FolderBadge::Tools => "Tools",
            FolderBadge::Image => "Image",
            FolderBadge::Sound => "Sound",
            FolderBadge::Code => "Code",
            FolderBadge::Scene => "Scene",
            FolderBadge::Warning => "Warning",
            FolderBadge::Check => "Check Mark",
            FolderBadge::Package => "Package",
        }
    }

    /// The badge spelled `key`, if there is one.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.key() == key)
    }
}

/// How the Project panel draws one folder. The default (the theme's colour, no badge) is not kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderStyle {
    #[serde(default, skip_serializing_if = "is_default_color")]
    pub color: FolderColor,
    #[serde(default, skip_serializing_if = "is_no_badge")]
    pub badge: FolderBadge,
}

fn is_default_color(color: &FolderColor) -> bool {
    *color == FolderColor::Default
}

fn is_no_badge(badge: &FolderBadge) -> bool {
    *badge == FolderBadge::None
}

impl FolderStyle {
    pub fn is_default(&self) -> bool {
        *self == FolderStyle::default()
    }
}

/// The styled folders of a project, by path relative to the project folder (with `/`).
pub type FolderStyles = BTreeMap<String, FolderStyle>;

/// Whether `path` can be a key: relative, `/`-separated, without `.` or `..` parts.
fn good_key(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH
        && !path.contains('\\')
        && !path.starts_with('/')
        && !path.contains(':')
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

/// `styles` without what a project file may not hold: keys that are not plain relative paths,
/// default styles, and those past [`MAX_STYLED`]. A project whose file was changed by hand still
/// opens; only the bad entries are left out.
pub(crate) fn kept(styles: FolderStyles) -> FolderStyles {
    styles.into_iter().filter(|(path, style)| good_key(path) && !style.is_default()).take(MAX_STYLED).collect()
}

/// The open project's folder styles; none outside a project or when its file cannot be read.
pub fn styles_of(session: &Session) -> FolderStyles {
    session.project_dir().and_then(project_file_in).and_then(|file| ProjectFile::read(&file).ok()).map(|p| p.folders).unwrap_or_default()
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// `path`'s place in the project folder (with `/`), when it is inside it and not the folder
/// itself. `path` must still exist, so both are spelled alike.
fn relative(project: &Path, path: &Path) -> Option<String> {
    crate::uses::relative_to(&canonical(project), &canonical(path))
}

/// The open project's file, read and allowed to write, with its folder styles changed by `change`.
/// Written only when they changed; returns the styles as they are now.
fn change_styles(session: &Session, change: impl FnOnce(&mut FolderStyles)) -> Result<FolderStyles, CommandError> {
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let file = project_file_in(dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    let path = session.allowed(&file, Access::Write)?;
    let mut project = ProjectFile::read(&path)?;
    let before = project.folders.clone();
    change(&mut project.folders);
    project.folders = kept(std::mem::take(&mut project.folders));
    if project.folders != before {
        project.version = PROJECT_VERSION;
        project.write(&path)?;
    }
    Ok(project.folders)
}

/// The project-relative path of a folder about to be renamed or deleted, to carry or drop its
/// style once that is done; `None` when it is not a folder of the open project or no folder in the
/// project has a style.
pub(crate) fn before_change(session: &Session, path: &Path) -> Option<String> {
    let project = session.project_dir()?;
    if !path.is_dir() {
        return None;
    }
    let relative = relative(project, path)?;
    let styles = styles_of(session);
    styles.keys().any(|key| under(key, &relative)).then_some(relative)
}

/// Whether `key` is the folder `folder` or a folder inside it.
fn under(key: &str, folder: &str) -> bool {
    key == folder || key.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// A styled folder `from` (as [`before_change`] gave it) is now at `to`: its style, and those of
/// the folders in it, go along. The folder has already moved, so a project file that cannot be
/// written leaves the styles behind and says so.
pub(crate) fn carry(session: &mut Session, from: &str, to: &Path) {
    let Some(to) = session.project_dir().and_then(|project| relative(project, to)) else {
        return forget(session, from);
    };
    let carried = change_styles(session, |styles| {
        let moving: Vec<String> = styles.keys().filter(|key| under(key, from)).cloned().collect();
        for key in moving {
            if let Some(style) = styles.remove(&key) {
                styles.insert(format!("{to}{}", &key[from.len()..]), style);
            }
        }
    });
    if let Err(error) = carried {
        session.say(crate::Level::Error, crate::msg!("The folder's colour and badge stayed with its old name: {error}", error = error));
    }
}

/// A styled folder `folder` (as [`before_change`] gave it) is gone: its style, and those of the
/// folders in it, go too.
pub(crate) fn forget(session: &mut Session, folder: &str) {
    if let Err(error) = change_styles(session, |styles| styles.retain(|key, _| !under(key, folder))) {
        session.say(crate::Level::Error, crate::msg!("The deleted folder's colour and badge are still in the project file: {error}", error = error));
    }
}

fn in_project(session: &Session) -> Result<(), crate::Message> {
    if session.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first")) }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "project.folder.style",
            label: "Set Folder Style",
            menu: "",
            shortcut: "",
            params: "{path, color?, badge?}: how the Project panel draws a folder of the project (relative to the project folder or absolute; not the project folder itself): color is default, red, orange, yellow, green, teal, blue, purple, pink or grey; badge, a small symbol in its lower-right corner, is none, star, heart, flag, lock, tools, image, sound, code, scene, warning, check or package. What is left out stays as it was; default and none together forget the folder's style. Kept in the project file (`folders`), so everyone on the project sees it; renaming the folder with asset.rename takes it along and asset.delete drops it. Records no undo step. Returns {path, color, badge}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: style_command,
        },
        CommandSpec {
            id: "project.folder.styles",
            label: "Folder Styles",
            menu: "",
            shortcut: "",
            params: "none; the open project's styled folders: {folders: {path: {color, badge}}}, paths relative to the project folder (see project.folder.style)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: styles_command,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StyleParams {
    path: PathBuf,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    badge: Option<String>,
}

fn shown(style: FolderStyle) -> Value {
    json!({ "color": style.color.key(), "badge": style.badge.key() })
}

fn style_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: StyleParams = parse(params)?;
    let color = match p.color.as_deref() {
        None => None,
        Some(key) => Some(FolderColor::from_key(key).ok_or_else(|| {
            let keys: Vec<&str> = FolderColor::ALL.iter().map(|c| c.key()).collect();
            CommandError::BadParams(format!("there is no folder colour {key:?}; they are {}", keys.join(", ")))
        })?),
    };
    let badge = match p.badge.as_deref() {
        None => None,
        Some(key) => Some(FolderBadge::from_key(key).ok_or_else(|| {
            let keys: Vec<&str> = FolderBadge::ALL.iter().map(|b| b.key()).collect();
            CommandError::BadParams(format!("there is no folder badge {key:?}; they are {}", keys.join(", ")))
        })?),
    };
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let folder = session.allowed(&project.join(&p.path), Access::Read)?;
    let not_ours = || CommandError::BadParams(format!("{} is not a folder of the project", folder.display()));
    if !folder.is_dir() {
        return Err(not_ours());
    }
    let key = relative(&project, &folder).ok_or_else(not_ours)?;
    if !good_key(&key) {
        return Err(not_ours());
    }
    let mut style = FolderStyle::default();
    let styles = change_styles(session, |styles| {
        style = styles.get(&key).copied().unwrap_or_default();
        if let Some(color) = color {
            style.color = color;
        }
        if let Some(badge) = badge {
            style.badge = badge;
        }
        if style.is_default() {
            styles.remove(&key);
        } else if styles.contains_key(&key) || styles.len() < MAX_STYLED {
            styles.insert(key.clone(), style);
        }
    })?;
    if !style.is_default() && !styles.contains_key(&key) {
        return Err(CommandError::BadParams(format!("a project keeps the styles of at most {MAX_STYLED} folders; reset some first")));
    }
    let mut answer = shown(style);
    answer["path"] = json!(key);
    Ok(answer)
}

fn styles_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: serde_json::Map<String, Value> = parse(params)?;
    let folders: serde_json::Map<String, Value> = styles_of(session).into_iter().map(|(path, style)| (path, shown(style))).collect();
    Ok(json!({ "folders": folders }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    fn project(name: &str) -> (crate::CommandRegistry, crate::Session, std::path::PathBuf) {
        let registry = crate::CommandRegistry::with_builtins();
        let mut session = crate::Session::default();
        let dir = std::env::temp_dir().join(format!("bayleaf-folder-styles-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
        std::fs::create_dir_all(dir.join("art").join("people")).unwrap();
        (registry, session, dir)
    }

    fn styles(registry: &crate::CommandRegistry, session: &mut crate::Session) -> serde_json::Value {
        registry.execute(session, "project.folder.styles", &json!({})).unwrap()["folders"].clone()
    }

    fn project_file(dir: &std::path::Path) -> std::path::PathBuf {
        crate::project_cmds::project_file_in(dir).unwrap()
    }

    #[test]
    fn a_folder_style_is_kept_in_the_project_file_and_follows_a_rename_and_goes_with_a_delete() {
        let (registry, mut session, dir) = project("follow");
        let run = |session: &mut crate::Session, id: &str, params: serde_json::Value| registry.execute(session, id, &params);
        run(&mut session, "project.folder.style", json!({"path": "art", "color": "teal", "badge": "star"})).unwrap();
        run(&mut session, "project.folder.style", json!({"path": dir.join("art").join("people"), "badge": "heart"})).unwrap();
        let file = std::fs::read_to_string(project_file(&dir)).unwrap();
        assert!(file.contains("\"teal\"") && file.contains("\"heart\""), "kept in the project file: {file}");

        run(&mut session, "asset.rename", json!({"path": "art", "name": "graphics"})).unwrap();
        let after = styles(&registry, &mut session);
        assert_eq!(after["graphics"], json!({"color": "teal", "badge": "star"}), "{after}");
        assert_eq!(after["graphics/people"]["badge"], "heart", "a folder inside goes along: {after}");
        assert!(after.get("art").is_none() && after.get("art/people").is_none(), "{after}");

        run(&mut session, "asset.delete", json!({"path": "graphics/people", "permanent": true})).unwrap();
        let after = styles(&registry, &mut session);
        assert!(after.get("graphics/people").is_none() && after.get("graphics").is_some(), "{after}");

        // Default and none together forget the style.
        run(&mut session, "project.folder.style", json!({"path": "graphics", "color": "default", "badge": "none"})).unwrap();
        assert_eq!(styles(&registry, &mut session), json!({}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_styles_refuse_unknown_names_and_folders_outside_the_project_or_the_roots() {
        let (registry, mut session, dir) = project("refuse");
        let run = |session: &mut crate::Session, params: serde_json::Value| registry.execute(session, "project.folder.style", &params);
        assert!(run(&mut session, json!({"path": "art", "color": "chartreuse"})).is_err());
        assert!(run(&mut session, json!({"path": "art", "badge": "skull"})).is_err());
        assert!(run(&mut session, json!({"path": "nowhere", "color": "red"})).is_err(), "not there");
        assert!(run(&mut session, json!({"path": "scenes/main.bscene", "color": "red"})).is_err(), "a file, not a folder");
        assert!(run(&mut session, json!({"path": ".", "color": "red"})).is_err(), "the project folder itself");
        let outside = std::env::temp_dir().join(format!("bayleaf-folder-styles-outside-{}", std::process::id()));
        std::fs::create_dir_all(&outside).unwrap();
        assert!(run(&mut session, json!({"path": outside, "color": "red"})).is_err(), "outside the project");
        assert!(run(&mut session, json!({"path": "../", "color": "red"})).is_err(), "above the project");

        let art = dir.join("art");
        session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&art)).unwrap()));
        assert!(run(&mut session, json!({"path": "art", "color": "red"})).is_err(), "the project file is outside the write roots");
        session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&art), std::slice::from_ref(&art)).unwrap()));
        assert!(run(&mut session, json!({"path": "scenes", "color": "red"})).is_err(), "the folder is outside the roots");
        session.set_confinement(None);
        assert_eq!(styles(&registry, &mut session), json!({}), "nothing refused was kept");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn a_project_file_from_before_folder_styles_opens_and_bad_entries_written_by_hand_are_left_out() {
        let (registry, mut session, dir) = project("older");
        let file = project_file(&dir);
        let mut text: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        text["version"] = json!(20);
        std::fs::write(&file, serde_json::to_string_pretty(&text).unwrap()).unwrap();
        registry.execute(&mut session, "project.open", &json!({"path": dir})).unwrap();
        assert_eq!(styles(&registry, &mut session), json!({}), "a version 20 project has no folder styles");
        registry.execute(&mut session, "project.folder.style", &json!({"path": "art", "color": "blue"})).unwrap();
        let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(written["version"], crate::project_cmds::PROJECT_VERSION, "written at the current version");
        assert!(written["version"].as_u64().unwrap() > 20);

        let mut text = written;
        text["folders"]["../outside"] = json!({"color": "red"});
        text["folders"]["C:/abs"] = json!({"color": "red"});
        std::fs::write(&file, serde_json::to_string_pretty(&text).unwrap()).unwrap();
        assert_eq!(styles(&registry, &mut session), json!({"art": {"color": "blue", "badge": "none"}}), "the project still opens without them");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
