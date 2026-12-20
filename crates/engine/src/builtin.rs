//! Built-in commands that do not belong to a feature area: about, undo, redo and the history.

use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, HistoryStep, MAX_UNDO_STEPS, Mutates, Prompt, Session, Snapshot, UNDO_BUDGET_BYTES, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "app.version",
            label: "About Bayleaf Engine",
            menu: "Help/About Bayleaf Engine",
            shortcut: "",
            params: "none",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: app_version,
        },
        CommandSpec {
            id: "edit.undo",
            label: "Undo",
            menu: "Edit/Undo",
            shortcut: "Ctrl+Z",
            params: "none",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| {
                crate::not_playing(s)?;
                if s.can_undo() { Ok(()) } else { Err(crate::msg!("nothing to undo")) }
            },
            run: undo,
        },
        CommandSpec {
            id: "edit.redo",
            label: "Redo",
            menu: "Edit/Redo",
            shortcut: "Ctrl+Y",
            params: "none",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| {
                crate::not_playing(s)?;
                if s.can_redo() { Ok(()) } else { Err(crate::msg!("nothing to redo")) }
            },
            run: redo,
        },
        CommandSpec {
            id: "edit.history",
            label: "Undo History",
            menu: "",
            shortcut: "",
            params: "none",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: history,
        },
    ]
}

fn app_version(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
    Ok(json!({ "name": "Bayleaf Engine", "version": env!("CARGO_PKG_VERSION") }))
}

fn undo(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let step = session.undo.pop().ok_or_else(|| CommandError::Said(crate::msg!("nothing to undo")))?;
    let command = step.command.clone();
    let opposite = take_back(session, step)?;
    let doc = opposite.before.doc();
    session.redo.push(opposite);
    session.settle(doc);
    Ok(json!({ "undone": command }))
}

fn redo(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let step = session.redo.pop().ok_or_else(|| CommandError::Said(crate::msg!("nothing to redo")))?;
    let command = step.command.clone();
    let opposite = take_back(session, step)?;
    let doc = opposite.before.doc();
    session.undo.push(opposite);
    session.settle(doc);
    Ok(json!({ "redone": command }))
}

/// Puts `step`'s document back, then the files a plugin's command wrote in it, and returns the
/// step that goes the other way.
fn take_back(session: &mut Session, step: HistoryStep) -> Result<HistoryStep, CommandError> {
    let current = restore(session, step.before)?;
    let mut files = Vec::with_capacity(step.files.len());
    for (path, before) in step.files.into_iter().rev() {
        match crate::put_file_back(&path, before.as_deref()) {
            Ok(now) => files.push((path, now)),
            // The document went back: a file that cannot is said, and drops out of the step.
            Err(why) => session.log(crate::Level::Error, why),
        }
    }
    files.reverse();
    let mut kept = Vec::with_capacity(step.kept.len());
    for (path, before) in step.kept.into_iter().rev() {
        match crate::plugins::held::put_back(session, &path, before) {
            Ok(now) => kept.push((path, now)),
            Err(why) => session.log(crate::Level::Error, why),
        }
    }
    kept.reverse();
    if !files.is_empty() || !kept.is_empty() {
        session.plugins.geometry.stale_all();
    }
    Ok(HistoryStep { command: step.command, before: current, merge_key: None, serial: step.serial, files, kept })
}

/// The steps that can be undone (oldest first) and redone (next first), each with the command,
/// the document it changes, the bytes it keeps and for a scene step the objects it holds.
fn history(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: crate::play::NoParams = parse(params)?;
    let row = |step: &HistoryStep| {
        let mut row = json!({ "command": step.command, "kind": step.before.kind(), "bytes": step.len() });
        if let Snapshot::Scene(changes) = &step.before {
            row["objects"] = json!(changes.iter().map(bayleaf_scene::changes::Changes::objects).sum::<usize>());
        }
        row
    };
    Ok(json!({
        "undo": session.undo.iter().map(row).collect::<Vec<_>>(),
        "redo": session.redo.iter().rev().map(row).collect::<Vec<_>>(),
        "bytes": session.history_bytes(),
        "budgetBytes": UNDO_BUDGET_BYTES,
        "maxSteps": MAX_UNDO_STEPS,
    }))
}

/// Puts a snapshot back and returns the state it replaced, for the opposite stack.
fn restore(session: &mut Session, snapshot: Snapshot) -> Result<Snapshot, CommandError> {
    match snapshot {
        // The newest changes go back first. What each replaced does it again, so the opposite
        // step holds those in the opposite order: the last put back is the first done again.
        Snapshot::Scene(steps) => {
            let mut redo = Vec::with_capacity(steps.len());
            for changes in steps.iter().rev() {
                match session.scene.undo_changes(changes) {
                    Ok(again) => redo.push(again),
                    Err(error) => {
                        // Left as it was; the scene steps no longer fit it, so they go.
                        for again in redo.iter().rev() {
                            let _ = session.scene.undo_changes(again);
                        }
                        session.forget(|s| matches!(s, Snapshot::Scene(_)));
                        return Err(CommandError::Said(crate::msg!("the scene cannot be taken back: {error}; its undo steps were dropped", error = error)));
                    }
                }
            }
            session.dirty = true;
            Ok(Snapshot::Scene(redo))
        }
        Snapshot::Graph(id, _) => {
            let graph = snapshot.to_graph()?;
            // The step's own graph, wherever its tab is: it becomes the one in use.
            session.activate_graph(id).map_err(|_| CommandError::Said(crate::msg!("the graph of this step is closed")))?;
            let open = session.graph.as_mut().ok_or_else(|| CommandError::Said(crate::msg!("the graph of this step is closed")))?;
            let current = Snapshot::graph(id, &open.graph);
            open.graph = graph;
            open.dirty = true;
            Ok(current)
        }
        Snapshot::Timeline(_) => crate::timeline_cmds::restore(session, &snapshot),
        #[cfg(feature = "terrain")]
        Snapshot::Terrain(maps) => {
            let mut current = Vec::with_capacity(maps.len());
            for (path, bytes) in maps {
                let now = crate::terrain_cmds::put_back(session, &path, &bytes)?;
                current.push((path, now));
            }
            session.dirty = true;
            Ok(Snapshot::Terrain(current))
        }
        // Written at once, so put back at once; what they held instead goes the other way.
        Snapshot::Files(files) => {
            let mut current = Vec::with_capacity(files.len());
            for (path, before) in files.into_iter().rev() {
                let now = crate::put_file_back(&path, before.as_deref()).map_err(|why| CommandError::Said(crate::msg!("{why}", why = why)))?;
                current.push((path, now));
            }
            current.reverse();
            Ok(Snapshot::Files(current))
        }
    }
}
