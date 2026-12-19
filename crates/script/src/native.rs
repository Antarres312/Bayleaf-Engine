//! Native scripts: Rust scripts built into an exported game's player (native mode). Each one runs
//! as machine code with no sandbox, and reaches the host through the same host functions as a
//! WebAssembly script: a small generated module (the trampoline) imports every host function and
//! exports each again as `call_<name>`, and the SDK's bridge copies a call's texts and numbers into
//! that module's memory and calls through it. So every check and fault of the host applies.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use bayleaf_script_sdk::native::NativeScript;

/// Every host function: name, parameter types and result type (empty for none), as WebAssembly
/// types them. The trampoline imports them all, so one missing from the host stops it loading.
const HOST_FUNCTIONS: &[(&str, &str, &str)] = &[
    ("log", "i32 i32", ""),
    ("draw", "i32 f32 f32 f32 f32 f32 f32 f32 f32 f32 f32 f32", "i32"),
    ("draw_text", "i32 i32 f32 f32 f32 f32 f32 f32 f32", "i32"),
    ("transform_get", "i32", ""),
    ("transform_set", "i32", ""),
    ("property", "i32 i32", "f32"),
    ("property_whole", "i32 i32", "i32"),
    ("property_vector", "i32 i32 i32", "i32"),
    ("property_text", "i32 i32 i32 i32", "i32"),
    ("property_object", "i32 i32", "i32"),
    ("property_set", "i32 i32 f32 f32 f32", "i32"),
    ("property_set_text", "i32 i32 i32 i32", "i32"),
    ("time", "", "f64"),
    ("key_down", "i32 i32", "i32"),
    ("pointer", "i32", "i32"),
    ("pointer_over_interface", "", "i32"),
    ("pointer_locked", "", "i32"),
    ("pointer_lock", "i32", "i32"),
    ("pointer_motion", "i32", "i32"),
    ("wheel", "", "f32"),
    ("touch_count", "", "i32"),
    ("touch_point", "i32 i32", "i32"),
    ("gesture", "i32", "f32"),
    ("gesture_at", "i32", "i32"),
    ("gravity", "i32", "i32"),
    ("math_pow", "f32 f32", "f32"),
    ("mouse_down", "i32", "i32"),
    ("self_handle", "", "i32"),
    ("slot_select", "i32", "i32"),
    ("find", "i32 i32", "i32"),
    ("find_with", "i32 i32 i32", "i32"),
    ("count_with", "i32 i32", "i32"),
    ("name_of", "i32 i32 i32", "i32"),
    ("object_ref", "i32", "i32"),
    ("scene_load", "i32 i32 i32", "i32"),
    ("particles_play", "i32", "i32"),
    ("particles_stop", "i32", "i32"),
    ("particles_burst", "i32 i32", "i32"),
    ("animation_play", "i32 i32 i32 f32 i32", "i32"),
    ("animation_stop", "i32 f32", "i32"),
    ("animation_number", "i32 i32 i32 f32", "i32"),
    ("morph_set", "i32 i32 i32 f32", "i32"),
    ("morph_clear", "i32 i32 i32", "i32"),
    ("animation_flag", "i32 i32 i32 i32", "i32"),
    ("animation_trigger", "i32 i32 i32", "i32"),
    ("animation_state", "i32 i32 i32", "i32"),
    ("limb_weight", "i32 i32 i32 f32", "i32"),
    ("limb_target", "i32 i32 i32 i32", "i32"),
    ("limp_set", "i32 i32", "i32"),
    ("joint_transform", "i32 i32 i32 i32", "i32"),
    ("tree_number", "i32 i32 i32", "f64"),
    ("tree_vector", "i32 i32 i32 i32", "i32"),
    ("tree_object", "i32 i32 i32", "i32"),
    ("tree_set_number", "i32 i32 i32 f64", "i32"),
    ("tree_set_vector", "i32 i32 i32 f32 f32 f32", "i32"),
    ("tree_set_object", "i32 i32 i32 i32", "i32"),
    ("tree_text", "i32 i32 i32 i32 i32", "i32"),
    ("tree_set_text", "i32 i32 i32 i32 i32", "i32"),
    ("tree_list_len", "i32 i32 i32", "i32"),
    ("tree_list_get", "i32 i32 i32 i32 i32", "i32"),
    ("tree_list_text", "i32 i32 i32 i32 i32 i32", "i32"),
    ("tree_list_put", "i32 i32 i32 i32 i32 i32", "i32"),
    ("tree_list_remove", "i32 i32 i32 i32", "i32"),
    ("tree_list_clear", "i32 i32 i32", "i32"),
    ("tree_map_count", "i32 i32 i32", "i32"),
    ("tree_map_key", "i32 i32 i32 i32 i32 i32", "i32"),
    ("tree_map_get", "i32 i32 i32 i32 i32", "i32"),
    ("tree_map_text", "i32 i32 i32 i32 i32 i32", "i32"),
    ("tree_map_put", "i32 i32 i32 i32 i32 i32", "i32"),
    ("tree_map_remove", "i32 i32 i32 i32 i32", "i32"),
    ("tree_map_clear", "i32 i32 i32", "i32"),
    ("tree_finish", "i32 i32", "i32"),
    ("ui_set_text", "i32 i32 i32 i32 i32", "i32"),
    ("ui_set_value", "i32 i32 i32 f64", "i32"),
    ("ui_show", "i32 i32 i32 i32", "i32"),
    ("ui_add", "i32 i32 i32 i32 i32 i32 i32", "i32"),
    ("ui_remove", "i32 i32 i32", "i32"),
    ("ui_value", "i32 i32 i32", "f64"),
    ("ui_text", "i32 i32 i32 i32 i32", "i32"),
    ("ui_set_style", "i32 i32 i32 i32 i32 i32 i32", "i32"),
    ("ui_class", "i32 i32 i32 i32 i32 i32", "i32"),
    ("ui_focus", "i32 i32 i32", "i32"),
    ("text_get", "i32 i32 i32 i32", "i32"),
    ("text_count", "i32 i32 i32 i32 i32", "i32"),
    ("language_get", "i32 i32", "i32"),
    ("language_at", "i32 i32 i32", "i32"),
    ("language_set", "i32 i32", "i32"),
    ("save_slot", "i32 i32 i32 i32 i32", "i32"),
    ("load_slot", "i32 i32", "i32"),
    ("delete_slot", "i32 i32", "i32"),
    ("list_slots", "i32 i32 i32 i32", "i32"),
    ("sound_play", "i32", "i32"),
    ("sound_stop", "i32", "i32"),
    ("sound_play_at", "i32 i32 f32 f32 f32 f32", "i32"),
    ("sound_group_volume", "i32 i32", "f32"),
    ("sound_group_set_volume", "i32 i32 f32", "i32"),
    ("timeline_play", "i32", "i32"),
    ("timeline_stop", "i32", "i32"),
    ("cutscene_play", "i32", "i32"),
    ("cutscene_stop", "i32", "i32"),
    ("cutscene_pause", "i32 i32", "i32"),
    ("cutscene_seek", "i32 f32", "i32"),
    ("cutscene_playing", "i32", "i32"),
    ("scene_unload", "i32 i32", "i32"),
    ("pack_load", "i32 i32", "i32"),
    ("pack_unload", "i32 i32", "i32"),
    ("pack_progress", "i32 i32", "f32"),
    ("scene_load_progress", "", "f32"),
    ("added_scene", "i32 i32 i32 i32", "i32"),
    ("object_of", "i32", "i32"),
    ("component_get", "i32 i32 i32 i32 i32 i32", "i32"),
    ("component_set", "i32 i32 i32 i32 i32 i32", "i32"),
    ("transform_get_of", "i32 i32", ""),
    ("transform_set_of", "i32 i32", ""),
    ("parent_of", "i32", "i32"),
    ("child_count", "i32", "i32"),
    ("child_of", "i32 i32", "i32"),
    ("world_transform_of", "i32 i32", "i32"),
    ("world_axes_of", "i32 i32", "i32"),
    ("world_place_of", "i32 i32", "i32"),
    ("position_get_of", "i32 i32", ""),
    ("position_set_of", "i32 i32", ""),
    ("spawn", "i32 i32 f32 f32 f32", "i32"),
    ("destroy", "i32", "i32"),
    ("send", "i32 i32 i32 f32", "i32"),
    ("message_name", "i32 i32", "i32"),
    ("pad_connected", "", "i32"),
    ("pad_can_vibrate", "", "i32"),
    ("pad_vibrate", "f32 f32 f32", "i32"),
    ("apply_impulse", "i32 f32 f32 f32", "i32"),
    ("character_walk", "i32 f32 f32 f32", "i32"),
    ("action", "i32 i32", "f32"),
    ("action_state", "i32 i32", "i32"),
    ("character_jump", "i32 f32", "i32"),
    ("character_drop_through", "i32 f32", "i32"),
    ("character_velocity", "i32 i32", "i32"),
    ("character_set_velocity", "i32 f32 f32 f32", "i32"),
    ("character_push", "i32 f32 f32 f32", "i32"),
    ("character_grounded", "i32", "i32"),
    ("nav_path", "i32 i32 i32", "i32"),
    ("nav_move_to", "i32 f32 f32 f32", "i32"),
    ("nav_stop", "i32", "i32"),
    ("nav_status", "i32", "i32"),
    ("set_velocity", "i32 f32 f32 f32", "i32"),
    ("velocity_of", "i32 i32", "i32"),
    ("spline_sample", "i32 f32 i32", "i32"),
    ("raycast", "f32 f32 f32 f32 f32 f32 f32 i32", "i32"),
    ("sweep", "i32 i32", "i32"),
    ("overlap", "i32 i32 i32 i32 i32", "i32"),
    ("raycast_all", "i32 i32 i32 i32", "i32"),
    ("layer_of", "i32", "i32"),
    ("layer_set", "i32 i32", "i32"),
    ("active_of", "i32", "i32"),
    ("active_in_world", "i32", "i32"),
    ("active_set", "i32 i32", "i32"),
    ("sprite_image", "i32 i32 i32", "i32"),
    ("picture_refresh", "i32", "i32"),
    ("layer_named", "i32 i32", "i32"),
    ("layer_name", "i32 i32 i32", "i32"),
    ("layer_mask", "i32 i32", "i32"),
    ("lighting_get", "i32 i32 i32", "i32"),
    ("lighting_set", "i32 i32 i32", "i32"),
    ("pad_axis", "i32", "f32"),
    ("pad_button", "i32", "i32"),
    ("state_get", "i32 i32 i32 i32 i32", "i32"),
    ("state_set", "i32 i32 i32 i32 f64", "i32"),
    ("game_end", "i32", "i32"),
    ("input_map_set", "i32 i32 i32", "i32"),
    ("binding_listen", "i32 i32 i32", "i32"),
    ("binding_cancel", "", "i32"),
    ("binding_listening", "", "i32"),
    ("binding_reset", "i32 i32", "i32"),
    ("binding_get", "i32 i32 i32 i32 i32 i32", "i32"),
    ("binding_conflicts", "i32 i32 i32 i32", "i32"),
    ("data_get", "i32 i32 i32 i32 i32", "i32"),
    ("data_text", "i32 i32 i32 i32 i32 i32", "i32"),
    ("data_len", "i32 i32 i32 i32", "i32"),
    ("data_item", "i32 i32 i32 i32 i32 i32", "i32"),
    ("data_item_text", "i32 i32 i32 i32 i32 i32 i32", "i32"),
    ("data_key", "i32 i32 i32 i32 i32 i32 i32", "i32"),
    ("data_entry", "i32 i32 i32 i32 i32 i32 i32", "i32"),
    ("data_entry_text", "i32 i32 i32 i32 i32 i32 i32 i32", "i32"),
    ("event_send", "i32 i32 i32 i32 i32", "i32"),
    ("event_number", "i32", "f32"),
    ("event_whole", "i32", "i32"),
    ("event_flag", "i32", "i32"),
    ("event_vector", "i32 i32", "f32"),
    ("event_object", "i32", "i32"),
    ("event_text", "i32 i32 i32", "i32"),
    ("script_component", "i32 i32 i32", "i32"),
    ("component_is", "i32 i32 i32 i32", "i32"),
    ("component_count", "i32", "i32"),
    ("self_component", "", "i32"),
    ("event_send_to", "i32 i32 i32 i32 i32 i32", "i32"),
    ("event_subscribe", "i32 i32 i32 i32", "i32"),
    ("event_unsubscribe", "i32 i32 i32 i32", "i32"),
    ("event_source", "", "i32"),
    ("event_source_component", "", "i32"),
    ("call_function", "i32 i32 i32 i32 i32 i32 i32 i32", "i32"),
    ("call_text", "i32 i32 i32", "i32"),
    ("call_return", "i32 i32", "i32"),
];

/// Pages of exchange memory (64 KiB each) a native script's calls copy their texts and numbers through.
const EXCHANGE_PAGES: u32 = 4;

/// The WebAssembly text of the trampoline module.
fn trampoline_text() -> String {
    let mut imports = String::new();
    let mut exports = String::new();
    for (name, params, result) in HOST_FUNCTIONS {
        let params: Vec<&str> = params.split_whitespace().collect();
        let declared = if params.is_empty() { String::new() } else { format!(" (param {})", params.join(" ")) };
        let returns = if result.is_empty() { String::new() } else { format!(" (result {result})") };
        imports.push_str(&format!("  (import \"bayleaf\" \"{name}\" (func ${name}{declared}{returns}))\n"));
        let gets: String = (0..params.len()).map(|i| format!(" local.get {i}")).collect();
        exports.push_str(&format!("  (func (export \"call_{name}\"){declared}{returns}{gets} call ${name})\n"));
    }
    format!(
        "(module\n{imports}  (import \"native\" \"init\" (func $init))\n  (import \"native\" \"start\" (func $start))\n  (import \"native\" \"update\" (func $update (param f32)))\n  (import \"native\" \"message\" (func $message (param f32)))\n  (import \"native\" \"draw\" (func $draw_event))\n  (import \"native\" \"draw_selected\" (func $draw_selected_event))\n  (import \"native\" \"describe\" (func $describe (result i64)))\n  (import \"native\" \"call\" (func $call_function_of (param i32) (result i32)))\n  (memory (export \"memory\") {EXCHANGE_PAGES})\n  (func (export \"bayleaf_abi\") (result i32) i32.const {abi})\n  (func (export \"bayleaf_init\") call $init)\n  (func (export \"bayleaf_start\") call $start)\n  (func (export \"bayleaf_update\") (param f32) local.get 0 call $update)\n  (func (export \"bayleaf_message\") (param f32) local.get 0 call $message)\n  (func (export \"bayleaf_draw\") call $draw_event)\n  (func (export \"bayleaf_draw_selected\") call $draw_selected_event)\n  (func (export \"bayleaf_describe\") (result i64) call $describe)\n  (func (export \"bayleaf_call\") (param i32) (result i32) local.get 0 call $call_function_of)\n{exports})",
        abi = crate::ABI_VERSION
    )
}

/// The trampoline module's bytes, assembled once.
pub(crate) fn trampoline() -> Result<&'static [u8], String> {
    static BYTES: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    BYTES
        .get_or_init(|| wat::parse_str(trampoline_text()).map_err(|e| format!("the native script bridge does not assemble: {e}")))
        .as_deref()
        .map_err(Clone::clone)
}

/// The native script built in for the module at `path`, if any: one registered under a path that
/// `path` ends with (`scripts/mover.wasm`).
pub(crate) fn find(natives: &[(PathBuf, NativeScript)], path: &Path) -> Option<NativeScript> {
    natives.iter().find(|(module, _)| path.ends_with(module)).map(|(_, script)| *script)
}
