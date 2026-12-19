//! Camera Pictures (`picture.*`): a picture file's size, asking cameras to draw their pictures
//! again, and reading a camera's picture back as a PNG file. The pictures themselves are drawn by
//! the renderer, before each frame that shows them; a camera draws into one through its Camera
//! Picture component (`cameraPicture`, set with the component commands).

use bayleaf_core::StableId;
use bayleaf_render::assets::picture::PictureFile;
use bayleaf_scene::components::{Camera, CameraPicture};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "picture.setSize",
            label: "Set Camera Picture Size",
            menu: "",
            shortcut: "",
            params: "{path, width, height}: sets the size of the Camera Picture file at path (relative to the project folder, a .bpicture made by asset.create with kind cameraPicture), each side 16 to 2048 pixels. Returns {path, width, height}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: set_size,
        },
        CommandSpec {
            id: "picture.refresh",
            label: "Draw Camera Picture Again",
            menu: "",
            shortcut: "",
            params: "{id?}: asks the camera on object id whose Camera Picture is on, or every one in the scene, to draw its picture again at the next frame a view or scene.render draws (pictures that refresh every frame or every few frames are drawn then anyway; editing the scene also asks). Returns {cameras: [id]}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: refresh,
        },
        CommandSpec {
            id: "picture.save",
            label: "Save Camera Picture",
            menu: "",
            shortcut: "",
            params: "{id, path}: draws the scene as the game shows it now and writes the picture the camera on object id draws into its Camera Picture as a PNG file at path (written where the session may write). Returns {path, picture, width, height, warnings}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: save,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeParams {
    path: std::path::PathBuf,
    width: u32,
    height: u32,
}

fn set_size(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SizeParams = parse(params)?;
    if !bayleaf_render::assets::picture::is_picture(&p.path) {
        return Err(CommandError::BadParams(format!("path must be a Camera Picture (.{})", bayleaf_render::assets::picture::EXTENSION)));
    }
    let picture = PictureFile::new(p.width, p.height).map_err(CommandError::BadParams)?;
    let path = session.allowed(&session.script_dir().join(&p.path), Access::Write)?;
    PictureFile::load(&path).map_err(CommandError::Failed)?;
    picture.save(&path).map_err(CommandError::Failed)?;
    Ok(json!({ "path": path, "width": picture.width, "height": picture.height }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefreshParams {
    #[serde(default)]
    id: Option<StableId>,
}

/// The cameras of the scene whose Camera Picture is on, in hierarchy order.
fn picture_cameras(session: &Session) -> Vec<StableId> {
    let scene = &session.scene;
    scene
        .world_matrices()
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| scene.get::<Camera>(*id).is_some() && bayleaf_scene::components::draws_picture(scene, *id))
        .collect()
}

/// The camera on object `id` whose Camera Picture is on, or why it is not one.
fn picture_camera(session: &Session, id: StableId) -> Result<CameraPicture, CommandError> {
    let scene = &session.scene;
    if !scene.contains(id) {
        return Err(CommandError::Failed(format!("no object {id}")));
    }
    if scene.get::<Camera>(id).is_none() {
        return Err(CommandError::Failed(format!("object {id} has no Camera")));
    }
    let picture = scene.get::<CameraPicture>(id).ok_or_else(|| CommandError::Failed(format!("object {id} has no Camera Picture")))?;
    if !picture.on {
        return Err(CommandError::Failed(format!("the Camera Picture of object {id} is off")));
    }
    if picture.picture.is_empty() {
        return Err(CommandError::Failed(format!("the Camera Picture of object {id} names no picture file")));
    }
    Ok(picture.clone())
}

fn refresh(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: RefreshParams = parse(params)?;
    let cameras = ask_refresh(session, p.id)?;
    Ok(json!({ "cameras": cameras }))
}

/// Asks the camera on object `id` whose Camera Picture is on, or (`None`) every one, to draw its
/// picture again at the next frame drawn; returns the cameras asked. What `picture.refresh` does,
/// and a script's request to draw a picture again.
pub(crate) fn ask_refresh(session: &mut Session, id: Option<StableId>) -> Result<Vec<StableId>, CommandError> {
    let cameras = match id {
        Some(id) => {
            picture_camera(session, id)?;
            vec![id]
        }
        None => picture_cameras(session),
    };
    if cameras.is_empty() {
        return Err(CommandError::Failed("the scene has no camera whose Camera Picture is on".to_owned()));
    }
    session.scene.refresh_pictures(id);
    Ok(cameras)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveParams {
    id: StableId,
    path: std::path::PathBuf,
}

fn save(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SaveParams = parse(params)?;
    // Checked before any drawing.
    let out = session.allowed(&session.script_dir().join(&p.path), Access::Write)?;
    let picture = picture_camera(session, p.id)?;
    let named = picture.picture.replace('\\', "/");
    let crate::scene_cmds::Drawing { pictures, warnings, .. } = crate::scene_cmds::draw_pictures(session)?;
    let Some((_, image)) = pictures.into_iter().find(|(path, _)| *path == named) else {
        let why = if warnings.is_empty() { "it was not drawn".to_owned() } else { warnings.join("; ") };
        return Err(CommandError::Failed(format!("the camera on object {} drew no picture: {why}", p.id)));
    };
    image.write_png(&out).map_err(|e| CommandError::Failed(e.to_string()))?;
    Ok(json!({ "path": out, "picture": named, "width": image.width, "height": image.height, "warnings": warnings }))
}
