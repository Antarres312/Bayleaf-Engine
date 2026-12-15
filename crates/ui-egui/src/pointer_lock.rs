//! Holding the pointer for a game that locked it (`pointer_lock` in a script): hidden and held
//! over the game view while that view may have it, with the mouse's own motion going to the game.
//! Esc always frees it. The editor's Game view and the player share this.

use std::collections::HashSet;

use bayleaf_engine::Session;

/// How the window holds the pointer: macOS locks it in place and has no confining, Windows and X11
/// confine it to the window and have no lock, so there it is put back over the view each frame.
const GRAB: egui::CursorGrab = if cfg!(any(target_os = "macos", target_arch = "wasm32")) { egui::CursorGrab::Locked } else { egui::CursorGrab::Confined };

/// Whether the pointer is held for the game now.
#[derive(Default)]
pub struct PointerLock {
    held: bool,
    /// Esc freed the pointer and is still down: the game does not see it until it comes up.
    escape_down: bool,
    /// A game view held or offered to hold the pointer this frame.
    shown: bool,
}

impl PointerLock {
    /// At the start of a frame, before the game's keys are read: a pointer held in a view that no
    /// longer shows, or for a game that no longer wants it, is freed; Esc frees a locked pointer
    /// and stays out of `keys` until it comes up. True when Esc freed it this frame.
    pub fn begin_frame(&mut self, ctx: &egui::Context, session: &mut Session, keys: &mut HashSet<String>) -> bool {
        let freed = session.pointer_lock_wanted() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if freed {
            session.release_pointer_lock();
            self.escape_down = true;
        }
        if self.escape_down && !keys.remove("Escape") {
            self.escape_down = false;
        }
        if self.held && !(self.shown && session.pointer_lock_wanted()) {
            self.set_held(ctx, session, false);
        }
        self.shown = false;
        freed
    }

    /// Each frame a game view shows, over `rect`: holds the pointer while the game wants it and
    /// `allowed` (the view has the focus), frees it otherwise, and gives the game the mouse's own
    /// motion while the pointer is over the view (`hovered`) or held.
    pub fn hold(&mut self, ctx: &egui::Context, session: &mut Session, rect: egui::Rect, allowed: bool, hovered: bool) {
        self.shown = true;
        let mut want = session.pointer_lock_wanted() && allowed && ctx.input(|i| i.focused);
        // A browser locks the pointer only in answer to a click.
        if cfg!(target_arch = "wasm32") && want && !self.held {
            want = ctx.input(|i| i.pointer.any_click());
        }
        if want != self.held {
            self.set_held(ctx, session, want);
        }
        if self.held && GRAB == egui::CursorGrab::Confined && ctx.input(|i| i.pointer.latest_pos()).is_none_or(|p| p.distance(rect.center()) > 2.0) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CursorPosition(rect.center()));
        }
        if (self.held || hovered)
            && let Some(moved) = ctx.input(|i| i.pointer.motion())
        {
            session.add_mouse_motion([moved.x, -moved.y], [rect.width(), rect.height()]);
        }
    }

    /// Whether the pointer is held for the game now.
    pub fn is_held(&self) -> bool {
        self.held
    }

    fn set_held(&mut self, ctx: &egui::Context, session: &mut Session, held: bool) {
        self.held = held;
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorGrab(if held { GRAB } else { egui::CursorGrab::None }));
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorVisible(!held));
        session.set_pointer_locked(held);
    }
}
