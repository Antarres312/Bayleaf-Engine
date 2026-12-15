//! Baking light in the background. Bake Light (the menu's and a Baked Light Area's card's) takes
//! the scene as it stands and works out its light on a thread of its own, so the editor stays in
//! use; the status bar shows how far it is with Cancel, and says how it went when it is done (read
//! out by screen readers). The areas that named no file then name the one baked for them, as one
//! undo step. While the game plays, that waits until it stops.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use bayleaf_engine::bake_cmds::{BakeProgress, Baked};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT};

/// A bake running on a thread of its own.
pub(crate) struct Running {
    started: Instant,
    /// The steps the whole bake takes, which `progress` counts up to.
    steps: usize,
    areas: usize,
    progress: Arc<BakeProgress>,
    answer: mpsc::Receiver<Result<Baked, bayleaf_engine::CommandError>>,
}

/// The editor's bake: the one running, and what the status bar said when the last one ended.
#[derive(Default)]
pub(crate) struct Bakes {
    pub(crate) running: Option<Running>,
    /// The status bar's line about the last bake, read out while the status bar shows it.
    pub(crate) said: Option<String>,
}

impl Bakes {
    /// The share of the running bake done, 0 to 1; `None` while none runs.
    pub(crate) fn fraction(&self) -> Option<f32> {
        self.running.as_ref().map(|r| r.progress.done() as f32 / r.steps.max(1) as f32)
    }
}

/// Starts baking light with `light.bake`'s params: checked and taken from the scene now, then baked
/// on a thread of its own. A refusal, or a bake already running, shows in the status bar.
pub(crate) fn start(editor: &mut Editor, params: &Value) {
    let label = tl("Bake Light");
    if editor.bakes.running.is_some() {
        editor.status = tf("{command}: {error}", &[("command", label), ("error", tl("a bake is already running"))]);
        return;
    }
    let job = match bayleaf_engine::bake_cmds::prepare(&editor.session, params) {
        Ok(job) => job,
        Err(error) => {
            editor.status = tf("{command}: {error}", &[("command", label), ("error", &crate::i18n::failure(&error))]);
            return;
        }
    };
    let progress = Arc::new(BakeProgress::default());
    let (sender, answer) = mpsc::channel();
    let (steps, areas) = (job.steps(), job.areas());
    let watched = Arc::clone(&progress);
    std::thread::spawn(move || {
        let _ = sender.send(bayleaf_engine::bake_cmds::run(&job, &watched));
    });
    editor.bakes.said = None;
    editor.status = tn(areas as u64, "Baking the light of 1 area…", "Baking the light of {n} areas…");
    editor.bakes.running = Some(Running { started: Instant::now(), steps, areas, progress, answer });
}

/// Takes the bake's answer once it came (and the game is not playing): the areas name their new
/// files, and the status bar says how it went.
pub(crate) fn poll(editor: &mut Editor, ctx: &egui::Context) {
    let Some(running) = &editor.bakes.running else { return };
    if editor.session.is_playing() {
        ctx.request_repaint_after(Duration::from_millis(250));
        return;
    }
    let answer = match running.answer.try_recv() {
        Ok(answer) => Some(answer),
        Err(mpsc::TryRecvError::Disconnected) => None,
        Err(mpsc::TryRecvError::Empty) => {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
    };
    let (took, areas) = (running.started.elapsed(), running.areas);
    editor.bakes.running = None;
    let said = match answer {
        Some(Ok(baked)) => {
            let finished = baked.areas();
            let mut problem = None;
            for (id, value) in baked.names() {
                let params = json!({ "id": id, "component": "bakedLightArea", "value": value });
                if let Err(error) = editor.registry.execute_merging(&mut editor.session, "scene.component.set", &params, Some("bake light names")) {
                    problem = Some(crate::i18n::failure(&error));
                }
            }
            match problem {
                Some(problem) => tf("Light baked, but an area could not name its file: {problem}", &[("problem", &problem)]),
                None if baked.stopped() => tf(
                    "Bake cancelled: {finished} of {areas} areas finished; the others keep the light they had",
                    &[("finished", &finished.to_string()), ("areas", &areas.to_string())],
                ),
                None => {
                    let seconds = format!("{:.1}", took.as_secs_f32());
                    tf("{baked} in {seconds} s", &[("baked", &tn(areas as u64, "Light baked for 1 area", "Light baked for {n} areas")), ("seconds", &seconds)])
                }
            }
        }
        Some(Err(error)) => tf("Light not baked: {problem}", &[("problem", &crate::i18n::failure(&error))]),
        None => tl("Light not baked: the bake stopped without an answer").to_owned(),
    };
    editor.status = said.clone();
    editor.bakes.said = Some(said);
}

/// While light bakes: how far it is, in the status bar, with Cancel.
pub(crate) fn status_indicator(editor: &mut Editor, ui: &mut egui::Ui) {
    let Some(running) = &editor.bakes.running else { return };
    let fraction = editor.bakes.fraction().unwrap_or(0.0).clamp(0.0, 1.0);
    let stopping = running.progress.stopped();
    let text =
        if stopping { tl("Stopping the bake…").to_owned() } else { tf("Baking light: {percent}%", &[("percent", &format!("{:.0}", fraction * 100.0))]) };
    ui.add(egui::ProgressBar::new(fraction).desired_width(200.0).text(text));
    let cancel = ui
        .add_enabled(!stopping, egui::Button::new(tl("Cancel Bake")).min_size(egui::vec2(0.0, ROW_HEIGHT)))
        .on_hover_text(tl("Stop baking; areas not finished keep the light they had"))
        .on_disabled_hover_text(tl("Stopping…"));
    if cancel.clicked() {
        running.progress.stop();
    }
    ui.add_space(theme::GAP);
}
