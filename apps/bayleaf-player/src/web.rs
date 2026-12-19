//! The web player: the page's `index.html` (written by Export Game for the web) loads this module,
//! which reads `game.pack` into the game's files, opens the project from it and runs the game in
//! the page's canvas. Saved values are kept in the browser's storage for the site, by game.
//!
//! The pack is read by range requests: its first bytes and table of contents as the page loads,
//! then each file when the game asks for it (`read_part`), so a large game starts without its whole
//! pack downloaded. A server that does not answer range requests sends the whole pack instead,
//! which is then read from memory, and the page and the console say so.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use bayleaf_engine::pack::{HEAD, PACK_FILE, mount, mount_by_parts, table_end};
use bayleaf_engine::{CommandRegistry, Session};
use eframe::egui;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Where the pack's files are in the game's file store.
const GAME_ROOT: &str = "/game";
/// The page's canvas and status line (see `web_export::index_html`).
const CANVAS_ID: &str = "bayleaf-game";
const STATUS_ID: &str = "bayleaf-status";
/// How often changed saved values are written to the browser's storage, in seconds.
const KEEP_EVERY: f64 = 2.0;
/// How many bytes of the pack's parts read by range requests are kept, so a file the game reads
/// again is not asked for again; past it, they are let go.
const KEPT_PARTS: usize = 64 * 1024 * 1024;

/// The pack's parts read lately, by place and length, and their bytes in all.
type Parts = (std::collections::HashMap<(u64, u64), Vec<u8>>, usize);

std::thread_local! {
    static PARTS: std::cell::RefCell<Parts> = Default::default();
}

/// The start of the browser storage keys of this game's files: `bayleaf/<game>/`.
static STORAGE_PREFIX: OnceLock<String> = OnceLock::new();

/// Runs when the page has loaded the module. In a game's web player with its plugins built in (the
/// `wrapped` feature), that player's own start registers them and then calls this.
#[cfg_attr(not(feature = "wrapped"), wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn start() {
    // What eframe and the player say goes to the browser's console.
    let _ = eframe::WebLogger::init(log::LevelFilter::Info);
    wasm_bindgen_futures::spawn_local(async {
        if let Err(problem) = begin().await {
            status(Some(&problem));
        }
    });
}

/// What a browser call that failed said.
fn said(error: wasm_bindgen::JsValue) -> String {
    error.as_string().or_else(|| js_sys::JSON::stringify(&error).ok().and_then(|s| s.as_string())).unwrap_or_else(|| format!("{error:?}"))
}

/// Shows a message in the page's status line, or hides it.
fn status(message: Option<&str>) {
    let Some(element) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(STATUS_ID)) else { return };
    match message {
        Some(text) => {
            element.set_text_content(Some(text));
            let _ = element.remove_attribute("hidden");
        }
        None => {
            let _ = element.set_attribute("hidden", "");
        }
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

/// The game's files kept in the browser (its saved values), back into the game's file store.
fn restore_kept(prefix: &str) {
    let Some(storage) = storage() else { return };
    let count = storage.length().unwrap_or(0);
    for index in 0..count {
        let Some(key) = storage.key(index).ok().flatten() else { continue };
        let Some(relative) = key.strip_prefix(prefix) else { continue };
        if let Some(text) = storage.get_item(&key).ok().flatten() {
            bayleaf_core::files::mount(&Path::new(GAME_ROOT).join(relative), text.into_bytes());
        }
    }
}

async fn begin() -> Result<(), String> {
    let window = web_sys::window().ok_or("this page has no window")?;
    let document = window.document().ok_or("this page has no document")?;
    let canvas = document
        .get_element_by_id(CANVAS_ID)
        .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        .ok_or_else(|| format!("the page has no canvas with the id {CANVAS_ID}"))?;

    let count = read_pack(&window).await.map_err(|e| format!("The game could not be loaded: {e}."))?;
    log::info!("game pack opened: {count} files");

    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    // Sound starts quiet: the browser lets it play after the first click or key (`wake_sound`).
    session.set_sound(true);
    // What scripts draw is for the editor's views; a game keeps none.
    session.set_script_drawings(false);
    session.set_script_tracing(false);
    let game = PathBuf::from(GAME_ROOT);
    let name = bayleaf_engine::project_cmds::project_file_in(&game)
        .and_then(|f| bayleaf_core::files::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["name"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "game".to_owned());
    let prefix = STORAGE_PREFIX.get_or_init(|| format!("bayleaf/{name}/"));
    restore_kept(prefix);
    // A game that cannot start shows why over the canvas.
    let failure = match super::open(&registry, &mut session, &game) {
        Ok(title) => {
            document.set_title(&title);
            None
        }
        Err(e) if session.scene_path().is_some() => Some(e),
        Err(e) => return Err(e),
    };

    log::info!("game opened; starting the renderer");
    let options = eframe::WebOptions { wgpu_options: bayleaf_ui_egui::wgpu_configuration(), ..Default::default() };
    // A phone or tablet shows the game's on-screen controls from the start, before a finger touches.
    if web_sys::window().is_some_and(|w| w.navigator().max_touch_points() > 0) {
        session.set_touch_device(true);
    }
    // The page's address asks for the Frame Readout with `?frame-readout`, as the program's launch option.
    let readout = window.location().search().is_ok_and(|query| query.trim_start_matches('?').split('&').any(|part| part == "frame-readout"));
    let player = super::Player::new(session, failure, false, None, readout);
    let element: web_sys::Element = canvas.clone().into();
    eframe::WebRunner::new()
        .start(
            canvas,
            options,
            Box::new(move |cc| {
                // Screen readers hear the game's interface through a hidden copy of it in the page.
                super::access::page::start(&cc.egui_ctx, &element);
                Ok(Box::new(player) as Box<dyn eframe::App>)
            }),
        )
        .await
        .map_err(|e| format!("The game could not start in this browser: {}", said(e)))?;
    log::info!("game running");
    status(None);
    Ok(())
}

/// What a request for part of the pack gave back: that part and the pack's size, or (from a server
/// that does not answer range requests) the whole pack.
enum Fetched {
    Part { bytes: Vec<u8>, total: u64 },
    Whole(Vec<u8>),
}

/// Asks for the bytes `first..=last` of the pack.
async fn fetch_part(window: &web_sys::Window, first: u64, last: u64) -> Result<Fetched, String> {
    let headers = web_sys::Headers::new().map_err(said)?;
    headers.set("Range", &format!("bytes={first}-{last}")).map_err(said)?;
    let init = web_sys::RequestInit::new();
    init.set_headers(&headers);
    let response = JsFuture::from(window.fetch_with_str_and_init(PACK_FILE, &init)).await.map_err(said)?;
    let response: web_sys::Response = response.dyn_into().map_err(|_| "the browser gave no answer".to_owned())?;
    if !response.ok() {
        return Err(format!("{PACK_FILE} answered {} {}", response.status(), response.status_text()));
    }
    let partial = response.status() == 206;
    let range = response.headers().get("Content-Range").ok().flatten();
    let buffer = JsFuture::from(response.array_buffer().map_err(said)?).await.map_err(said)?;
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
    if !partial {
        return Ok(Fetched::Whole(bytes));
    }
    // `bytes first-last/total`
    let total = range.as_deref().and_then(|r| r.rsplit('/').next()).and_then(|t| t.trim().parse().ok());
    let total = total.ok_or_else(|| format!("{PACK_FILE} was sent in part without the size of the whole"))?;
    Ok(Fetched::Part { bytes, total })
}

/// Reads the pack into the game's files: its table of contents now, by range requests, and each file
/// when the game asks for it; the whole pack from a server that sends only whole files. Returns how
/// many files it holds.
async fn read_pack(window: &web_sys::Window) -> Result<usize, String> {
    let root = Path::new(GAME_ROOT);
    let (first, total) = match fetch_part(window, 0, HEAD - 1).await? {
        Fetched::Whole(bytes) => return read_whole(root, &bytes),
        Fetched::Part { bytes, total } => (bytes, total),
    };
    let Some(end) = table_end(&first)? else {
        // A first-version pack has no table of contents: it is read whole.
        return match fetch_part(window, 0, total.saturating_sub(1)).await? {
            Fetched::Part { bytes, .. } | Fetched::Whole(bytes) => mount(root, &bytes),
        };
    };
    let head = if end <= first.len() as u64 {
        first
    } else {
        match fetch_part(window, first.len() as u64, end - 1).await? {
            Fetched::Part { bytes, .. } => [first, bytes].concat(),
            Fetched::Whole(bytes) => return read_whole(root, &bytes),
        }
    };
    let (mounted, _) = mount_by_parts(root, &head, total, Arc::new(read_part))?;
    log::info!("{PACK_FILE} is read by range requests: {} bytes of its {total} so far", head.len());
    Ok(mounted.len())
}

/// The whole pack, from a server that sends only whole files, read from memory; the page and the
/// console say why the game took longer to load.
fn read_whole(root: &Path, bytes: &[u8]) -> Result<usize, String> {
    let why = "This server does not answer range requests, so the game was downloaded whole before it started.";
    log::warn!("{why} {PACK_FILE}: {} bytes", bytes.len());
    status(Some(why));
    mount(root, bytes)
}

/// Reads `len` bytes of the pack from `at` with a range request, when the game asks for a file. The
/// game's file reads cannot wait, so the request waits for its answer (a request the browser makes
/// synchronously); each file is one request.
fn read_part(at: u64, len: u64) -> std::io::Result<Vec<u8>> {
    if let Some(kept) = PARTS.with(|parts| parts.borrow().0.get(&(at, len)).cloned()) {
        return Ok(kept);
    }
    let bytes = fetch_part_now(at, len)?;
    PARTS.with(|parts| {
        let (kept, size) = &mut *parts.borrow_mut();
        if *size + bytes.len() > KEPT_PARTS {
            kept.clear();
            *size = 0;
        }
        if bytes.len() <= KEPT_PARTS {
            *size += bytes.len();
            kept.insert((at, len), bytes.clone());
        }
    });
    Ok(bytes)
}

/// Asks for `len` bytes of the pack from `at` and waits for them.
fn fetch_part_now(at: u64, len: u64) -> std::io::Result<Vec<u8>> {
    let failed = |e: wasm_bindgen::JsValue| std::io::Error::other(format!("{PACK_FILE} could not be read: {}", said(e)));
    if len == 0 {
        return Ok(Vec::new());
    }
    let request = web_sys::XmlHttpRequest::new().map_err(failed)?;
    request.open_with_async("GET", PACK_FILE, false).map_err(failed)?;
    request.set_request_header("Range", &format!("bytes={at}-{}", at + len - 1)).map_err(failed)?;
    // A waiting request gives text only: this text type keeps each byte as one character.
    request.override_mime_type("text/plain; charset=x-user-defined").map_err(failed)?;
    request.send().map_err(failed)?;
    let status = request.status().map_err(failed)?;
    let text = request.response_text().map_err(failed)?.unwrap_or_default();
    let bytes: Vec<u8> = text.chars().map(|c| (u32::from(c) & 0xff) as u8).collect();
    match status {
        206 => Ok(bytes),
        // The whole pack again, from a server that stopped answering range requests.
        200 => {
            let start = usize::try_from(at).map_err(|_| std::io::Error::other("the game pack is too large for this browser"))?;
            let end = start.saturating_add(usize::try_from(len).unwrap_or(usize::MAX));
            bytes.get(start..end).map(<[u8]>::to_vec).ok_or_else(|| std::io::Error::other(format!("{PACK_FILE} is cut short")))
        }
        other => Err(std::io::Error::other(format!("{PACK_FILE} answered {other} to a range request"))),
    }
}

/// Every few seconds, saved values that scripts changed go to the browser's storage, since a page
/// can be closed at any moment without the game stopping.
pub(crate) fn keep_saved(session: &mut Session, ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    let due = ctx.data_mut(|d| {
        let last = d.get_temp_mut_or(egui::Id::unique("bayleaf kept saved"), 0.0);
        let due = now - *last >= KEEP_EVERY;
        if due {
            *last = now;
        }
        due
    });
    if !due {
        return;
    }
    session.keep_saved_values();
    let (Some(prefix), Some(storage)) = (STORAGE_PREFIX.get(), storage()) else { return };
    for path in bayleaf_core::files::take_written() {
        let Ok(relative) = path.strip_prefix(GAME_ROOT) else { continue };
        let key = format!("{prefix}{}", relative.to_string_lossy());
        // A file removed since (a deleted save slot) is forgotten.
        if !bayleaf_core::files::is_file(&path) {
            let _ = storage.remove_item(&key);
            continue;
        }
        let Ok(text) = bayleaf_core::files::read_to_string(&path) else { continue };
        if storage.set_item(&key, &text).is_err() {
            web_sys::console::warn_1(&format!("{key} could not be kept: the browser's storage for this site is full or turned off").into());
        }
    }
}

/// A browser plays a page's sound only once it is used: each click, touch or key asks for it, which
/// does nothing once it plays.
pub(crate) fn wake_sound(session: &mut Session, ctx: &egui::Context) {
    let used = ctx.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e, egui::Event::PointerButton { pressed: true, .. } | egui::Event::Key { pressed: true, .. } | egui::Event::Touch { .. }))
    });
    if used {
        session.resume_sound();
    }
}

/// Says in the console when the first frame is drawn, so a page that stops before it shows where.
pub(crate) fn frame_done() {
    static DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !DRAWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
        log::info!("first frame drawn");
    }
}
