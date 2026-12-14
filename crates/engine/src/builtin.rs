//! Built-in commands that do not belong to a feature area: about, undo and redo.

use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, HistoryStep, Mutates, Prompt, Session, Snapshot, always};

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
    ]
}

fn app_version(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
    Ok(json!({ "name": "Bayleaf Engine", "version": env!("CARGO_PKG_VERSION") }))
}

fn undo(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let step = session.undo.pop().ok_or_else(|| CommandError::Said(crate::msg!("nothing to undo")))?;
    let command = step.command.clone();
    let current = restore(session, step.before)?;
    session.redo.push(HistoryStep { command: step.command, before: current, merge_key: None });
    Ok(json!({ "undone": command }))
}

fn redo(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let step = session.redo.pop().ok_or_else(|| CommandError::Said(crate::msg!("nothing to redo")))?;
    let command = step.command.clone();
    let current = restore(session, step.before)?;
    session.undo.push(HistoryStep { command: step.command, before: current, merge_key: None });
    Ok(json!({ "redone": command }))
}

/// Puts a snapshot back and returns the state it replaced, for the opposite stack.
fn restore(session: &mut Session, snapshot: Snapshot) -> Result<Snapshot, CommandError> {
    match snapshot {
        Snapshot::Scene(_) => {
            let current = Snapshot::scene(&session.scene);
            session.scene = snapshot.to_scene()?;
            session.dirty = true;
            Ok(current)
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
    }
}
