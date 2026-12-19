//! Raw imports from the host (module `bayleaf`), wrapped in safe functions.
//! This is the only module in the SDK with `unsafe`; see `docs/script-abi.md` for the contract.

#![allow(unsafe_code)]

#[cfg(target_arch = "wasm32")]
mod raw {
    #[link(wasm_import_module = "bayleaf")]
    unsafe extern "C" {
        pub fn log(ptr: *const u8, len: usize);
        pub fn draw(kind: i32, ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32, size: f32, red: f32, green: f32, blue: f32, alpha: f32) -> i32;
        pub fn draw_text(ptr: *const u8, len: usize, x: f32, y: f32, z: f32, red: f32, green: f32, blue: f32, alpha: f32) -> i32;
        pub fn transform_get(out: *mut f32);
        pub fn transform_set(ptr: *const f32);
        pub fn property(key_ptr: *const u8, key_len: usize) -> f32;
        pub fn property_whole(key_ptr: *const u8, key_len: usize) -> i32;
        pub fn property_vector(key_ptr: *const u8, key_len: usize, out: *mut f32) -> i32;
        pub fn property_text(key_ptr: *const u8, key_len: usize, out: *mut u8, cap: usize) -> i32;
        pub fn property_object(key_ptr: *const u8, key_len: usize) -> i32;
        pub fn property_set(key_ptr: *const u8, key_len: usize, x: f32, y: f32, z: f32) -> i32;
        pub fn property_set_text(key_ptr: *const u8, key_len: usize, text_ptr: *const u8, text_len: usize) -> i32;
        pub fn time() -> f64;
        pub fn key_down(name_ptr: *const u8, name_len: usize) -> i32;
        pub fn pointer(out: *mut f32) -> i32;
        pub fn mouse_down(button: i32) -> i32;
        pub fn pointer_over_interface() -> i32;
        pub fn pointer_locked() -> i32;
        pub fn pointer_lock(on: i32) -> i32;
        pub fn pointer_motion(out: *mut f32) -> i32;
        pub fn wheel() -> f32;
        pub fn gravity(out: *mut f32) -> i32;
        pub fn self_handle() -> i32;
        pub fn find(name_ptr: *const u8, name_len: usize) -> i32;
        pub fn find_with(kind_ptr: *const u8, kind_len: usize, index: i32) -> i32;
        pub fn count_with(kind_ptr: *const u8, kind_len: usize) -> i32;
        pub fn name_of(handle: i32, out: *mut u8, cap: usize) -> i32;
        pub fn object_ref(handle: i32) -> i32;
        pub fn scene_load(path_ptr: *const u8, path_len: usize, additive: i32) -> i32;
        pub fn particles_play(handle: i32) -> i32;
        pub fn particles_stop(handle: i32) -> i32;
        pub fn particles_burst(handle: i32, count: i32) -> i32;
        pub fn animation_play(handle: i32, ptr: *const u8, len: usize, fade: f32, looping: i32) -> i32;
        pub fn animation_stop(handle: i32, fade: f32) -> i32;
        pub fn animation_number(handle: i32, ptr: *const u8, len: usize, value: f32) -> i32;
        pub fn morph_set(handle: i32, ptr: *const u8, len: usize, weight: f32) -> i32;
        pub fn morph_clear(handle: i32, ptr: *const u8, len: usize) -> i32;
        pub fn animation_flag(handle: i32, ptr: *const u8, len: usize, value: i32) -> i32;
        pub fn animation_trigger(handle: i32, ptr: *const u8, len: usize) -> i32;
        pub fn animation_state(handle: i32, out: *mut u8, cap: usize) -> i32;
        pub fn limb_weight(handle: i32, ptr: *const u8, len: usize, weight: f32) -> i32;
        pub fn limb_target(handle: i32, ptr: *const u8, len: usize, target: i32) -> i32;
        pub fn limp_set(handle: i32, limp: i32) -> i32;
        pub fn joint_transform(handle: i32, ptr: *const u8, len: usize, out: *mut f32) -> i32;
        pub fn tree_number(handle: i32, ptr: *const u8, len: usize) -> f64;
        pub fn tree_vector(handle: i32, ptr: *const u8, len: usize, out: *mut f32) -> i32;
        pub fn tree_object(handle: i32, ptr: *const u8, len: usize) -> i32;
        pub fn tree_set_number(handle: i32, ptr: *const u8, len: usize, value: f64) -> i32;
        pub fn tree_set_vector(handle: i32, ptr: *const u8, len: usize, x: f32, y: f32, z: f32) -> i32;
        pub fn tree_set_object(handle: i32, ptr: *const u8, len: usize, target: i32) -> i32;
        pub fn tree_text(handle: i32, ptr: *const u8, len: usize, out: *mut u8, cap: usize) -> i32;
        pub fn tree_set_text(handle: i32, ptr: *const u8, len: usize, text_ptr: *const u8, text_len: usize) -> i32;
        pub fn tree_list_len(handle: i32, ptr: *const u8, len: usize) -> i32;
        pub fn tree_list_get(handle: i32, ptr: *const u8, len: usize, index: i32, out: *mut u8) -> i32;
        pub fn tree_list_text(handle: i32, ptr: *const u8, len: usize, index: i32, out: *mut u8, cap: usize) -> i32;
        pub fn tree_list_put(handle: i32, ptr: *const u8, len: usize, op: i32, index: i32, value: *const u8) -> i32;
        pub fn tree_list_remove(handle: i32, ptr: *const u8, len: usize, index: i32) -> i32;
        pub fn tree_list_clear(handle: i32, ptr: *const u8, len: usize) -> i32;
        pub fn tree_map_count(handle: i32, ptr: *const u8, len: usize) -> i32;
        pub fn tree_map_key(handle: i32, ptr: *const u8, len: usize, index: i32, out: *mut u8, cap: usize) -> i32;
        pub fn tree_map_get(handle: i32, ptr: *const u8, len: usize, index: i32, out: *mut u8) -> i32;
        pub fn tree_map_text(handle: i32, ptr: *const u8, len: usize, index: i32, out: *mut u8, cap: usize) -> i32;
        pub fn tree_map_put(handle: i32, ptr: *const u8, len: usize, key_ptr: *const u8, key_len: usize, value: *const u8) -> i32;
        pub fn tree_map_remove(handle: i32, ptr: *const u8, len: usize, key_ptr: *const u8, key_len: usize) -> i32;
        pub fn tree_map_clear(handle: i32, ptr: *const u8, len: usize) -> i32;
        pub fn tree_finish(handle: i32, succeeded: i32) -> i32;
        pub fn ui_set_text(handle: i32, name_ptr: *const u8, name_len: usize, text_ptr: *const u8, text_len: usize) -> i32;
        pub fn ui_set_value(handle: i32, name_ptr: *const u8, name_len: usize, value: f64) -> i32;
        pub fn ui_show(handle: i32, name_ptr: *const u8, name_len: usize, visible: i32) -> i32;
        pub fn ui_add(handle: i32, parent_ptr: *const u8, parent_len: usize, what_ptr: *const u8, what_len: usize, name_ptr: *const u8, name_len: usize)
        -> i32;
        pub fn ui_remove(handle: i32, name_ptr: *const u8, name_len: usize) -> i32;
        pub fn ui_value(handle: i32, name_ptr: *const u8, name_len: usize) -> f64;
        pub fn ui_text(handle: i32, name_ptr: *const u8, name_len: usize, out: *mut u8, cap: usize) -> i32;
        pub fn ui_set_style(
            handle: i32,
            name_ptr: *const u8,
            name_len: usize,
            property_ptr: *const u8,
            property_len: usize,
            value_ptr: *const u8,
            value_len: usize,
        ) -> i32;
        pub fn ui_class(handle: i32, name_ptr: *const u8, name_len: usize, class_ptr: *const u8, class_len: usize, mode: i32) -> i32;
        pub fn ui_focus(handle: i32, name_ptr: *const u8, name_len: usize) -> i32;
        pub fn sound_play(handle: i32) -> i32;
        pub fn sound_stop(handle: i32) -> i32;
        pub fn timeline_play(handle: i32) -> i32;
        pub fn timeline_stop(handle: i32) -> i32;
        pub fn cutscene_play(handle: i32) -> i32;
        pub fn cutscene_stop(handle: i32) -> i32;
        pub fn cutscene_pause(handle: i32, paused: i32) -> i32;
        pub fn cutscene_seek(handle: i32, seconds: f32) -> i32;
        pub fn cutscene_playing(handle: i32) -> i32;
        pub fn sound_play_at(path_ptr: *const u8, path_len: usize, x: f32, y: f32, z: f32, volume: f32) -> i32;
        pub fn sound_group_volume(name_ptr: *const u8, name_len: usize) -> f32;
        pub fn sound_group_set_volume(name_ptr: *const u8, name_len: usize, volume: f32) -> i32;
        pub fn scene_unload(path_ptr: *const u8, path_len: usize) -> i32;
        pub fn pack_load(name_ptr: *const u8, name_len: usize) -> i32;
        pub fn pack_unload(name_ptr: *const u8, name_len: usize) -> i32;
        pub fn pack_progress(name_ptr: *const u8, name_len: usize) -> f32;
        pub fn scene_load_progress() -> f32;
        pub fn added_scene(index: i32, field: i32, out: *mut u8, cap: usize) -> i32;
        pub fn object_of(reference: i32) -> i32;
        pub fn component_get(handle: i32, c_ptr: *const u8, c_len: usize, f_ptr: *const u8, f_len: usize, out: *mut f32) -> i32;
        pub fn component_set(handle: i32, c_ptr: *const u8, c_len: usize, f_ptr: *const u8, f_len: usize, value: *const f32) -> i32;
        pub fn lighting_get(f_ptr: *const u8, f_len: usize, out: *mut f32) -> i32;
        pub fn lighting_set(f_ptr: *const u8, f_len: usize, value: *const f32) -> i32;
        pub fn transform_get_of(handle: i32, out: *mut f32);
        pub fn transform_set_of(handle: i32, ptr: *const f32);
        pub fn parent_of(handle: i32) -> i32;
        pub fn child_count(handle: i32) -> i32;
        pub fn child_of(handle: i32, index: i32) -> i32;
        pub fn world_transform_of(handle: i32, out: *mut f32) -> i32;
        pub fn world_axes_of(handle: i32, out: *mut f32) -> i32;
        pub fn world_place_of(handle: i32, ptr: *const f32) -> i32;
        pub fn position_get_of(handle: i32, out: *mut f64);
        pub fn position_set_of(handle: i32, ptr: *const f64);
        pub fn spawn(path_ptr: *const u8, path_len: usize, x: f32, y: f32, z: f32) -> i32;
        pub fn destroy(handle: i32) -> i32;
        pub fn send(handle: i32, name_ptr: *const u8, name_len: usize, value: f32) -> i32;
        pub fn message_name(out: *mut u8, cap: usize) -> i32;
        pub fn pad_connected() -> i32;
        pub fn apply_impulse(handle: i32, x: f32, y: f32, z: f32) -> i32;
        pub fn character_walk(handle: i32, x: f32, y: f32, z: f32) -> i32;
        pub fn action(name_ptr: *const u8, name_len: usize) -> f32;
        pub fn action_state(name_ptr: *const u8, name_len: usize) -> i32;
        pub fn character_jump(handle: i32, speed: f32) -> i32;
        pub fn character_drop_through(handle: i32, seconds: f32) -> i32;
        pub fn character_grounded(handle: i32) -> i32;
        pub fn character_velocity(handle: i32, out: *mut f32) -> i32;
        pub fn character_set_velocity(handle: i32, x: f32, y: f32, z: f32) -> i32;
        pub fn character_push(handle: i32, x: f32, y: f32, z: f32) -> i32;
        pub fn nav_path(args: *const f32, out: *mut u8, cap: i32) -> i32;
        pub fn nav_move_to(handle: i32, x: f32, y: f32, z: f32) -> i32;
        pub fn nav_stop(handle: i32) -> i32;
        pub fn nav_status(handle: i32) -> i32;
        pub fn set_velocity(handle: i32, x: f32, y: f32, z: f32) -> i32;
        pub fn velocity_of(handle: i32, out: *mut f32) -> i32;
        pub fn spline_sample(handle: i32, distance: f32, out: *mut f32) -> i32;
        pub fn raycast(ox: f32, oy: f32, oz: f32, dx: f32, dy: f32, dz: f32, max: f32, out: *mut f32) -> i32;
        pub fn sweep(args: *const f32, out: *mut f32) -> i32;
        pub fn overlap(kind: i32, layers: i32, args: *const f32, out: *mut u8, cap: i32) -> i32;
        pub fn raycast_all(args: *const f32, layers: i32, out: *mut u8, cap: i32) -> i32;
        pub fn layer_of(handle: i32) -> i32;
        pub fn layer_set(handle: i32, layer: i32) -> i32;
        pub fn active_of(handle: i32) -> i32;
        pub fn active_in_world(handle: i32) -> i32;
        pub fn active_set(handle: i32, on: i32) -> i32;
        pub fn sprite_image(handle: i32, ptr: *const u8, len: usize) -> i32;
        pub fn layer_named(name_ptr: *const u8, name_len: usize) -> i32;
        pub fn layer_name(layer: i32, out: *mut u8, cap: usize) -> i32;
        pub fn text_get(key_ptr: *const u8, key_len: usize, out: *mut u8, cap: usize) -> i32;
        pub fn text_count(key_ptr: *const u8, key_len: usize, count: i32, out: *mut u8, cap: usize) -> i32;
        pub fn language_get(out: *mut u8, cap: usize) -> i32;
        pub fn language_at(index: i32, out: *mut u8, cap: usize) -> i32;
        pub fn language_set(ptr: *const u8, len: usize) -> i32;
        pub fn save_slot(name_ptr: *const u8, name_len: usize, label_ptr: *const u8, label_len: usize, flags: i32) -> i32;
        pub fn load_slot(ptr: *const u8, len: usize) -> i32;
        pub fn delete_slot(ptr: *const u8, len: usize) -> i32;
        pub fn list_slots(index: i32, field: i32, out: *mut u8, cap: usize) -> i32;
        pub fn layer_mask(names_ptr: *const u8, names_len: usize) -> i32;
        pub fn pad_axis(index: i32) -> f32;
        pub fn pad_button(index: i32) -> i32;
        pub fn pad_can_vibrate() -> i32;
        pub fn pad_vibrate(strong: f32, weak: f32, seconds: f32) -> i32;
        pub fn touch_count() -> i32;
        pub fn touch_point(index: i32, out: *mut f32) -> i32;
        pub fn gesture(kind: i32) -> f32;
        pub fn gesture_at(out: *mut f32) -> i32;
        pub fn binding_listen(name_ptr: *const u8, name_len: usize, slot: i32) -> i32;
        pub fn binding_cancel() -> i32;
        pub fn binding_listening() -> i32;
        pub fn binding_reset(name_ptr: *const u8, name_len: usize) -> i32;
        pub fn binding_get(name_ptr: *const u8, name_len: usize, index: i32, readable: i32, out: *mut u8, cap: usize) -> i32;
        pub fn binding_conflicts(name_ptr: *const u8, name_len: usize, out: *mut u8, cap: usize) -> i32;
        pub fn state_get(scope: i32, handle: i32, name_ptr: *const u8, name_len: usize, out: *mut f64) -> i32;
        pub fn state_set(scope: i32, handle: i32, name_ptr: *const u8, name_len: usize, value: f64) -> i32;
        pub fn game_end(won: i32) -> i32;
        pub fn input_map_set(handle: i32, name_ptr: *const u8, name_len: usize) -> i32;
        pub fn event_send(handle: i32, name_ptr: *const u8, name_len: usize, values: *const u8, count: i32) -> i32;
        pub fn event_number(index: i32) -> f32;
        pub fn event_whole(index: i32) -> i32;
        pub fn event_flag(index: i32) -> i32;
        pub fn event_vector(index: i32, part: i32) -> f32;
        pub fn event_object(index: i32) -> i32;
        pub fn event_text(index: i32, out: *mut u8, cap: usize) -> i32;
        pub fn script_component(handle: i32, name_ptr: *const u8, name_len: usize) -> i32;
        pub fn component_is(handle: i32, script: i32, name_ptr: *const u8, name_len: usize) -> i32;
        pub fn component_count(handle: i32) -> i32;
        pub fn picture_refresh(handle: i32) -> i32;
        pub fn self_component() -> i32;
        pub fn event_send_to(handle: i32, script: i32, name_ptr: *const u8, name_len: usize, values: *const u8, count: i32) -> i32;
        pub fn event_subscribe(handle: i32, script: i32, name_ptr: *const u8, name_len: usize) -> i32;
        pub fn event_unsubscribe(handle: i32, script: i32, name_ptr: *const u8, name_len: usize) -> i32;
        pub fn event_source() -> i32;
        pub fn event_source_component() -> i32;
        pub fn call_function(handle: i32, script: i32, name_ptr: *const u8, name_len: usize, values: *const u8, count: i32, out: *mut u8, wanted: i32) -> i32;
        pub fn call_text(index: i32, out: *mut u8, cap: usize) -> i32;
        pub fn call_return(values: *const u8, count: i32) -> i32;
        pub fn slot_select(slot: i32) -> i32;
        pub fn frame_get(out: *mut u8, cap: i32) -> i32;
        pub fn frame_set(ptr: *const u8, count: i32);
        pub fn world_stamp() -> i64;
        pub fn data_get(f_ptr: *const u8, f_len: usize, n_ptr: *const u8, n_len: usize, out: *mut f32) -> i32;
        pub fn data_text(f_ptr: *const u8, f_len: usize, n_ptr: *const u8, n_len: usize, out: *mut u8, cap: usize) -> i32;
        pub fn data_len(f_ptr: *const u8, f_len: usize, n_ptr: *const u8, n_len: usize) -> i32;
        pub fn data_item(f_ptr: *const u8, f_len: usize, n_ptr: *const u8, n_len: usize, index: i32, out: *mut f32) -> i32;
        pub fn data_item_text(f_ptr: *const u8, f_len: usize, n_ptr: *const u8, n_len: usize, index: i32, out: *mut u8, cap: usize) -> i32;
        pub fn data_key(f_ptr: *const u8, f_len: usize, n_ptr: *const u8, n_len: usize, index: i32, out: *mut u8, cap: usize) -> i32;
        pub fn data_entry(f_ptr: *const u8, f_len: usize, n_ptr: *const u8, n_len: usize, k_ptr: *const u8, k_len: usize, out: *mut f32) -> i32;
        pub fn data_entry_text(f_ptr: *const u8, f_len: usize, n_ptr: *const u8, n_len: usize, k_ptr: *const u8, k_len: usize, out: *mut u8, cap: usize)
        -> i32;
    }

    /// `data_entry_text` with its three texts (the file, the field, the key) as pointer and length
    /// pairs, as the native bridge takes them too.
    ///
    /// # Safety
    /// As the import: each text is readable, and `out` has `cap` writable bytes.
    pub unsafe fn data_entry_text_of(texts: [(*const u8, usize); 3], out: *mut u8, cap: usize) -> i32 {
        let [(f, fl), (n, nl), (k, kl)] = texts;
        // SAFETY: the caller's promise is the import's.
        unsafe { data_entry_text(f, fl, n, nl, k, kl, out, cap) }
    }
}

/// Off WebAssembly, a script is built into the game (native mode): each import goes through the
/// [`crate::native::Bridge`] the host sets around the call, its texts and numbers copied through
/// the bridge's exchange memory. Without a bridge (a script's own unit tests) calls do nothing.
#[cfg(not(target_arch = "wasm32"))]
mod raw {
    use super::bridge::{Exchange, run};
    use crate::native::Value::{F32, F64, I32};

    /// The `len` bytes at `ptr`.
    ///
    /// # Safety
    /// `ptr` and `len` describe a live slice (any pointer when `len` is 0).
    unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
        if len == 0 {
            return &[];
        }
        // SAFETY: the caller promises `len` readable bytes at `ptr`.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }

    /// The `n` numbers at `ptr` as little-endian bytes, as the host reads them.
    ///
    /// # Safety
    /// `ptr` points to `n` readable `T`.
    unsafe fn numbers<T: Copy + Bytes>(ptr: *const T, n: usize) -> Vec<u8> {
        // SAFETY: the caller promises `n` readable values at `ptr`.
        let values = unsafe { std::slice::from_raw_parts(ptr, n) };
        values.iter().flat_map(|v| v.le()).collect()
    }

    /// Writes the numbers in `data` (little-endian, as the host wrote them) to `out`.
    ///
    /// # Safety
    /// `out` points to room for `data.len() / size_of::<T>()` values of `T`.
    unsafe fn numbers_out<T: Bytes>(out: *mut T, data: &[u8]) {
        for (i, chunk) in data.chunks_exact(std::mem::size_of::<T>()).enumerate() {
            // SAFETY: the caller promises room for every whole value in `data`.
            unsafe { out.add(i).write(T::from_le(chunk)) }
        }
    }

    /// Writes at most `cap` bytes of `data` to `out`.
    ///
    /// # Safety
    /// `out` points to `cap` writable bytes (any pointer when `cap` is 0).
    unsafe fn bytes_out(out: *mut u8, cap: usize, data: &[u8]) {
        let n = data.len().min(cap);
        if n > 0 {
            // SAFETY: `n` is at most `cap`, which the caller promises is writable at `out`.
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), out, n) }
        }
    }

    /// Numbers as the host stores them.
    trait Bytes: Sized {
        fn le(&self) -> Vec<u8>;
        fn from_le(bytes: &[u8]) -> Self;
    }

    impl Bytes for f32 {
        fn le(&self) -> Vec<u8> {
            self.to_le_bytes().to_vec()
        }
        fn from_le(bytes: &[u8]) -> Self {
            let mut b = [0u8; 4];
            b.copy_from_slice(bytes);
            f32::from_le_bytes(b)
        }
    }

    impl Bytes for f64 {
        fn le(&self) -> Vec<u8> {
            self.to_le_bytes().to_vec()
        }
        fn from_le(bytes: &[u8]) -> Self {
            let mut b = [0u8; 8];
            b.copy_from_slice(bytes);
            f64::from_le_bytes(b)
        }
    }

    fn len(n: usize) -> crate::native::Value {
        I32(i32::try_from(n).unwrap_or(i32::MAX))
    }

    /// A call with one text argument, returning a whole number (0 without a host).
    fn text_call(name: &'static str, text: &[u8], more: &[crate::native::Value]) -> i32 {
        run(|x| {
            let at = x.put(text)?;
            let mut args = vec![at, len(text.len())];
            args.extend_from_slice(more);
            x.call(name, &args)?.i32()
        })
        .unwrap_or(0)
    }

    /// A call with numbers first, then one text, returning a whole number (0 without a host).
    fn numbers_then_text(name: &'static str, before: &[crate::native::Value], text: &[u8]) -> i32 {
        run(|x| {
            let at = x.put(text)?;
            let mut args = before.to_vec();
            args.extend([at, len(text.len())]);
            x.call(name, &args)?.i32()
        })
        .unwrap_or(0)
    }

    /// A call with numbers, then one text, then more numbers, returning a whole number (0 without a
    /// host).
    fn around_text(name: &'static str, text: &[u8], before: &[crate::native::Value], after: &[crate::native::Value]) -> i32 {
        run(|x| {
            let at = x.put(text)?;
            let mut args = before.to_vec();
            args.extend([at, len(text.len())]);
            args.extend_from_slice(after);
            x.call(name, &args)?.i32()
        })
        .unwrap_or(0)
    }

    /// A call with plain numbers, returning a whole number (0 without a host).
    fn plain(name: &'static str, args: &[crate::native::Value]) -> i32 {
        run(|x| x.call(name, args)?.i32()).unwrap_or(0)
    }

    /// A call that writes `n` numbers of `T` for the script at the end of its arguments.
    fn with_out<T: Bytes>(name: &'static str, args: &[crate::native::Value], n: usize, x: &mut Exchange) -> Option<(crate::native::Value, Vec<u8>)> {
        let room = x.room(n * std::mem::size_of::<T>())?;
        let mut all = args.to_vec();
        all.push(room);
        let result = x.call(name, &all)?;
        Some((result, x.get(room, n * std::mem::size_of::<T>())?))
    }

    pub unsafe fn log(ptr: *const u8, n: usize) {
        // SAFETY: the safe wrappers pass a live slice.
        let text = unsafe { bytes(ptr, n) };
        text_call("log", text, &[]);
    }
    pub unsafe fn transform_get(out: *mut f32) {
        let data = run(|x| with_out::<f32>("transform_get", &[], 9, x).map(|(_, d)| d))
            .unwrap_or_else(|| [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0f32].iter().flat_map(|v| v.to_le_bytes()).collect());
        // SAFETY: callers pass room for 9 f32.
        unsafe { numbers_out(out, &data) }
    }
    pub unsafe fn transform_set(ptr: *const f32) {
        // SAFETY: callers pass 9 readable f32.
        let data = unsafe { numbers(ptr, 9) };
        run(|x| {
            let at = x.put(&data)?;
            x.call("transform_set", &[at])
        });
    }
    pub unsafe fn property(ptr: *const u8, n: usize) -> f32 {
        // SAFETY: the safe wrappers pass a live slice.
        let key = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(key)?;
            x.call("property", &[at, len(key.len())])?.f32()
        })
        .unwrap_or(f32::NAN)
    }
    pub unsafe fn property_whole(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("property_whole", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn property_vector(ptr: *const u8, n: usize, out: *mut f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let key = unsafe { bytes(ptr, n) };
        let (found, data) = run(|x| {
            let at = x.put(key)?;
            let (found, data) = with_out::<f32>("property_vector", &[at, len(key.len())], 3, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 3 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    pub unsafe fn property_text(ptr: *const u8, n: usize, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let key = unsafe { bytes(ptr, n) };
        let (full, data) = run(|x| {
            let at = x.put(key)?;
            let room = x.room(cap)?;
            let full = x.call("property_text", &[at, len(key.len()), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn property_object(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("property_object", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn property_set(ptr: *const u8, n: usize, x: f32, y: f32, z: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("property_set", unsafe { bytes(ptr, n) }, &[F32(x), F32(y), F32(z)])
    }
    pub unsafe fn property_set_text(ptr: *const u8, n: usize, t_ptr: *const u8, t_len: usize) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (key, text) = unsafe { (bytes(ptr, n), bytes(t_ptr, t_len)) };
        run(|x| {
            let k = x.put(key)?;
            let t = x.put(text)?;
            x.call("property_set_text", &[k, len(key.len()), t, len(text.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn time() -> f64 {
        run(|x| x.call("time", &[])?.f64()).unwrap_or(0.0)
    }
    pub unsafe fn key_down(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("key_down", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn pointer(out: *mut f32) -> i32 {
        let (inside, data) = run(|x| {
            let (inside, data) = with_out::<f32>("pointer", &[], 2, x)?;
            Some((inside.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 2 f32.
        unsafe { numbers_out(out, &data) }
        inside
    }
    pub unsafe fn mouse_down(button: i32) -> i32 {
        plain("mouse_down", &[I32(button)])
    }
    pub unsafe fn gravity(out: *mut f32) -> i32 {
        let (on, data) = run(|x| {
            let (on, data) = with_out::<f32>("gravity", &[], 3, x)?;
            Some((on.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 3 f32.
        unsafe { numbers_out(out, &data) };
        on
    }
    pub unsafe fn wheel() -> f32 {
        run(|x| x.call("wheel", &[])?.f32()).unwrap_or(0.0)
    }
    pub unsafe fn pointer_over_interface() -> i32 {
        plain("pointer_over_interface", &[])
    }
    pub unsafe fn pointer_locked() -> i32 {
        plain("pointer_locked", &[])
    }
    pub unsafe fn pointer_lock(on: i32) -> i32 {
        plain("pointer_lock", &[I32(on)])
    }
    pub unsafe fn pointer_motion(out: *mut f32) -> i32 {
        let (locked, data) = run(|x| {
            let (locked, data) = with_out::<f32>("pointer_motion", &[], 2, x)?;
            Some((locked.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 2 f32.
        unsafe { numbers_out(out, &data) };
        locked
    }
    pub unsafe fn self_handle() -> i32 {
        plain("self_handle", &[])
    }
    pub unsafe fn find(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("find", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn find_with(ptr: *const u8, n: usize, index: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("find_with", unsafe { bytes(ptr, n) }, &[I32(index)])
    }
    pub unsafe fn count_with(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("count_with", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn name_of(handle: i32, out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("name_of", &[I32(handle), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn object_ref(handle: i32) -> i32 {
        plain("object_ref", &[I32(handle)])
    }
    pub unsafe fn slot_select(slot: i32) -> i32 {
        plain("slot_select", &[I32(slot)])
    }
    pub unsafe fn scene_load(ptr: *const u8, n: usize, additive: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("scene_load", unsafe { bytes(ptr, n) }, &[I32(additive)])
    }
    pub unsafe fn particles_play(handle: i32) -> i32 {
        plain("particles_play", &[I32(handle)])
    }
    pub unsafe fn particles_stop(handle: i32) -> i32 {
        plain("particles_stop", &[I32(handle)])
    }
    pub unsafe fn particles_burst(handle: i32, count: i32) -> i32 {
        plain("particles_burst", &[I32(handle), I32(count)])
    }
    pub unsafe fn animation_play(handle: i32, ptr: *const u8, n: usize, fade: f32, looping: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("animation_play", unsafe { bytes(ptr, n) }, &[I32(handle)], &[F32(fade), I32(looping)])
    }
    pub unsafe fn animation_stop(handle: i32, fade: f32) -> i32 {
        plain("animation_stop", &[I32(handle), F32(fade)])
    }
    pub unsafe fn animation_number(handle: i32, ptr: *const u8, n: usize, value: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("animation_number", unsafe { bytes(ptr, n) }, &[I32(handle)], &[F32(value)])
    }
    pub unsafe fn morph_set(handle: i32, ptr: *const u8, n: usize, weight: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("morph_set", unsafe { bytes(ptr, n) }, &[I32(handle)], &[F32(weight)])
    }
    pub unsafe fn morph_clear(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("morph_clear", unsafe { bytes(ptr, n) }, &[I32(handle)], &[])
    }
    pub unsafe fn animation_flag(handle: i32, ptr: *const u8, n: usize, value: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("animation_flag", unsafe { bytes(ptr, n) }, &[I32(handle)], &[I32(value)])
    }
    pub unsafe fn animation_trigger(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("animation_trigger", unsafe { bytes(ptr, n) }, &[I32(handle)], &[])
    }
    pub unsafe fn limb_weight(handle: i32, ptr: *const u8, n: usize, weight: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("limb_weight", unsafe { bytes(ptr, n) }, &[I32(handle)], &[F32(weight)])
    }
    pub unsafe fn limb_target(handle: i32, ptr: *const u8, n: usize, target: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("limb_target", unsafe { bytes(ptr, n) }, &[I32(handle)], &[I32(target)])
    }
    pub unsafe fn limp_set(handle: i32, limp: i32) -> i32 {
        plain("limp_set", &[I32(handle), I32(limp)])
    }
    pub unsafe fn animation_state(handle: i32, out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("animation_state", &[I32(handle), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn joint_transform(handle: i32, ptr: *const u8, n: usize, out: *mut f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        let (found, data) = run(|x| {
            let at = x.put(name)?;
            let (found, data) = with_out::<f32>("joint_transform", &[I32(handle), at, len(name.len())], 9, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 9 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    pub unsafe fn ui_set_text(handle: i32, name_ptr: *const u8, name_len: usize, text_ptr: *const u8, text_len: usize) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (name, text) = unsafe { (bytes(name_ptr, name_len), bytes(text_ptr, text_len)) };
        run(|x| {
            let at = x.put(name)?;
            let text_at = x.put(text)?;
            x.call("ui_set_text", &[I32(handle), at, len(name.len()), text_at, len(text.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn ui_set_value(handle: i32, name_ptr: *const u8, name_len: usize, value: f64) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(name_ptr, name_len) };
        run(|x| {
            let at = x.put(name)?;
            x.call("ui_set_value", &[I32(handle), at, len(name.len()), F64(value)])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn ui_add(
        handle: i32,
        parent_ptr: *const u8,
        parent_len: usize,
        what_ptr: *const u8,
        what_len: usize,
        name_ptr: *const u8,
        name_len: usize,
    ) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (parent, what, name) = unsafe { (bytes(parent_ptr, parent_len), bytes(what_ptr, what_len), bytes(name_ptr, name_len)) };
        run(|x| {
            let p = x.put(parent)?;
            let w = x.put(what)?;
            let n = x.put(name)?;
            x.call("ui_add", &[I32(handle), p, len(parent.len()), w, len(what.len()), n, len(name.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn ui_set_style(
        handle: i32,
        name_ptr: *const u8,
        name_len: usize,
        property_ptr: *const u8,
        property_len: usize,
        value_ptr: *const u8,
        value_len: usize,
    ) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (name, property, value) = unsafe { (bytes(name_ptr, name_len), bytes(property_ptr, property_len), bytes(value_ptr, value_len)) };
        run(|x| {
            let n = x.put(name)?;
            let p = x.put(property)?;
            let v = x.put(value)?;
            x.call("ui_set_style", &[I32(handle), n, len(name.len()), p, len(property.len()), v, len(value.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn ui_class(handle: i32, name_ptr: *const u8, name_len: usize, class_ptr: *const u8, class_len: usize, mode: i32) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (name, class) = unsafe { (bytes(name_ptr, name_len), bytes(class_ptr, class_len)) };
        run(|x| {
            let n = x.put(name)?;
            let c = x.put(class)?;
            x.call("ui_class", &[I32(handle), n, len(name.len()), c, len(class.len()), I32(mode)])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn ui_focus(handle: i32, name_ptr: *const u8, name_len: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(name_ptr, name_len) };
        run(|x| {
            let at = x.put(name)?;
            x.call("ui_focus", &[I32(handle), at, len(name.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn ui_remove(handle: i32, name_ptr: *const u8, name_len: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(name_ptr, name_len) };
        run(|x| {
            let at = x.put(name)?;
            x.call("ui_remove", &[I32(handle), at, len(name.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn tree_number(handle: i32, ptr: *const u8, n: usize) -> f64 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(name)?;
            x.call("tree_number", &[I32(handle), at, len(name.len())])?.f64()
        })
        .unwrap_or(0.0)
    }
    pub unsafe fn tree_vector(handle: i32, ptr: *const u8, n: usize, out: *mut f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        let (found, data) = run(|x| {
            let at = x.put(name)?;
            let (found, data) = with_out::<f32>("tree_vector", &[I32(handle), at, len(name.len())], 3, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 3 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    pub unsafe fn tree_object(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("tree_object", unsafe { bytes(ptr, n) }, &[I32(handle)], &[])
    }
    pub unsafe fn tree_set_number(handle: i32, ptr: *const u8, n: usize, value: f64) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("tree_set_number", unsafe { bytes(ptr, n) }, &[I32(handle)], &[F64(value)])
    }
    pub unsafe fn tree_set_vector(handle: i32, ptr: *const u8, n: usize, x: f32, y: f32, z: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("tree_set_vector", unsafe { bytes(ptr, n) }, &[I32(handle)], &[F32(x), F32(y), F32(z)])
    }
    pub unsafe fn tree_set_object(handle: i32, ptr: *const u8, n: usize, target: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("tree_set_object", unsafe { bytes(ptr, n) }, &[I32(handle)], &[I32(target)])
    }
    /// A call that names a tree value and writes up to `cap` bytes of text at `out`; the text's
    /// whole length (-1 without a host).
    ///
    /// # Safety
    /// `ptr` and `n` describe a live slice, and `out` points to `cap` writable bytes.
    unsafe fn tree_text_call(name: &'static str, handle: i32, ptr: *const u8, n: usize, index: Option<i32>, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the caller promises a live slice.
        let value = unsafe { bytes(ptr, n) };
        let (full, data) = run(|x| {
            let at = x.put(value)?;
            let room = x.room(cap)?;
            let mut args = vec![I32(handle), at, len(value.len())];
            args.extend(index.map(I32));
            args.extend([room, len(cap)]);
            let full = x.call(name, &args)?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: the caller promises `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn tree_text(handle: i32, ptr: *const u8, n: usize, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice and `cap` writable bytes at `out`.
        unsafe { tree_text_call("tree_text", handle, ptr, n, None, out, cap) }
    }
    pub unsafe fn tree_set_text(handle: i32, ptr: *const u8, n: usize, text_ptr: *const u8, text_len: usize) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (name, text) = unsafe { (bytes(ptr, n), bytes(text_ptr, text_len)) };
        run(|x| {
            let at = x.put(name)?;
            let text_at = x.put(text)?;
            x.call("tree_set_text", &[I32(handle), at, len(name.len()), text_at, len(text.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn tree_list_len(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(name)?;
            x.call("tree_list_len", &[I32(handle), at, len(name.len())])?.i32()
        })
        .unwrap_or(-1)
    }
    pub unsafe fn tree_list_get(handle: i32, ptr: *const u8, n: usize, index: i32, out: *mut u8) -> i32 {
        // SAFETY: the safe wrappers pass a live slice and 16 writable bytes at `out`.
        unsafe { tree_slot_call("tree_list_get", handle, ptr, n, index, out) }
    }
    /// A call that names a tree value and an index, and writes the 16 bytes of one value at `out`;
    /// whether there was one (0 without a host).
    ///
    /// # Safety
    /// `ptr` and `n` describe a live slice, and `out` points to 16 writable bytes.
    unsafe fn tree_slot_call(call: &'static str, handle: i32, ptr: *const u8, n: usize, index: i32, out: *mut u8) -> i32 {
        // SAFETY: the caller promises a live slice.
        let name = unsafe { bytes(ptr, n) };
        let (found, data) = run(|x| {
            let at = x.put(name)?;
            let room = x.room(16)?;
            let found = x.call(call, &[I32(handle), at, len(name.len()), I32(index), room])?.i32()?;
            Some((found, x.get(room, 16)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: the caller promises 16 writable bytes at `out`.
        unsafe { bytes_out(out, 16, &data) }
        found
    }
    pub unsafe fn tree_list_text(handle: i32, ptr: *const u8, n: usize, index: i32, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice and `cap` writable bytes at `out`.
        unsafe { tree_text_call("tree_list_text", handle, ptr, n, Some(index), out, cap) }
    }
    /// `tree_list_put` with its value as a slot: a text goes into the exchange memory first.
    pub fn tree_list_put(handle: i32, name: &[u8], op: i32, index: i32, value: &super::EventSlot<'_>) -> i32 {
        run(|x| {
            let at = x.put(name)?;
            let place = match value {
                super::EventSlot::Text(text) => {
                    let crate::native::Value::I32(place) = x.put(text.as_bytes())? else { return None };
                    Some(u32::try_from(place).ok()?)
                }
                _ => None,
            };
            let listed = super::encode_event(std::slice::from_ref(value), |_| place)?;
            let slot = x.put(&listed)?;
            x.call("tree_list_put", &[I32(handle), at, len(name.len()), I32(op), I32(index), slot])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn tree_list_remove(handle: i32, ptr: *const u8, n: usize, index: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("tree_list_remove", unsafe { bytes(ptr, n) }, &[I32(handle)], &[I32(index)])
    }
    pub unsafe fn tree_list_clear(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("tree_list_clear", unsafe { bytes(ptr, n) }, &[I32(handle)], &[])
    }
    pub unsafe fn tree_map_count(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(name)?;
            x.call("tree_map_count", &[I32(handle), at, len(name.len())])?.i32()
        })
        .unwrap_or(-1)
    }
    pub unsafe fn tree_map_key(handle: i32, ptr: *const u8, n: usize, index: i32, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice and `cap` writable bytes at `out`.
        unsafe { tree_text_call("tree_map_key", handle, ptr, n, Some(index), out, cap) }
    }
    pub unsafe fn tree_map_get(handle: i32, ptr: *const u8, n: usize, index: i32, out: *mut u8) -> i32 {
        // SAFETY: the safe wrappers pass a live slice and 16 writable bytes at `out`.
        unsafe { tree_slot_call("tree_map_get", handle, ptr, n, index, out) }
    }
    pub unsafe fn tree_map_text(handle: i32, ptr: *const u8, n: usize, index: i32, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice and `cap` writable bytes at `out`.
        unsafe { tree_text_call("tree_map_text", handle, ptr, n, Some(index), out, cap) }
    }
    /// `tree_map_put` with its value as a slot: a text goes into the exchange memory first.
    pub fn tree_map_put(handle: i32, name: &[u8], key: &[u8], value: &super::EventSlot<'_>) -> i32 {
        run(|x| {
            let at = x.put(name)?;
            let key_at = x.put(key)?;
            let place = match value {
                super::EventSlot::Text(text) => {
                    let crate::native::Value::I32(place) = x.put(text.as_bytes())? else { return None };
                    Some(u32::try_from(place).ok()?)
                }
                _ => None,
            };
            let listed = super::encode_event(std::slice::from_ref(value), |_| place)?;
            let slot = x.put(&listed)?;
            x.call("tree_map_put", &[I32(handle), at, len(name.len()), key_at, len(key.len()), slot])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn tree_map_remove(handle: i32, ptr: *const u8, n: usize, key_ptr: *const u8, key_len: usize) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (name, key) = unsafe { (bytes(ptr, n), bytes(key_ptr, key_len)) };
        run(|x| {
            let at = x.put(name)?;
            let key_at = x.put(key)?;
            x.call("tree_map_remove", &[I32(handle), at, len(name.len()), key_at, len(key.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn tree_map_clear(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        around_text("tree_map_clear", unsafe { bytes(ptr, n) }, &[I32(handle)], &[])
    }
    pub unsafe fn tree_finish(handle: i32, succeeded: i32) -> i32 {
        plain("tree_finish", &[I32(handle), I32(succeeded)])
    }
    pub unsafe fn ui_value(handle: i32, name_ptr: *const u8, name_len: usize) -> f64 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(name_ptr, name_len) };
        run(|x| {
            let at = x.put(name)?;
            x.call("ui_value", &[I32(handle), at, len(name.len())])?.f64()
        })
        .unwrap_or(f64::NAN)
    }
    pub unsafe fn ui_text(handle: i32, name_ptr: *const u8, name_len: usize, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(name_ptr, name_len) };
        let (full, data) = run(|x| {
            let at = x.put(name)?;
            let room = x.room(cap)?;
            let full = x.call("ui_text", &[I32(handle), at, len(name.len()), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn ui_show(handle: i32, name_ptr: *const u8, name_len: usize, visible: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(name_ptr, name_len) };
        run(|x| {
            let at = x.put(name)?;
            x.call("ui_show", &[I32(handle), at, len(name.len()), I32(visible)])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn sound_play(handle: i32) -> i32 {
        plain("sound_play", &[I32(handle)])
    }
    pub unsafe fn sound_stop(handle: i32) -> i32 {
        plain("sound_stop", &[I32(handle)])
    }
    pub unsafe fn timeline_play(handle: i32) -> i32 {
        plain("timeline_play", &[I32(handle)])
    }
    pub unsafe fn timeline_stop(handle: i32) -> i32 {
        plain("timeline_stop", &[I32(handle)])
    }
    pub unsafe fn cutscene_play(handle: i32) -> i32 {
        plain("cutscene_play", &[I32(handle)])
    }
    pub unsafe fn cutscene_stop(handle: i32) -> i32 {
        plain("cutscene_stop", &[I32(handle)])
    }
    pub unsafe fn cutscene_pause(handle: i32, paused: i32) -> i32 {
        plain("cutscene_pause", &[I32(handle), I32(paused)])
    }
    pub unsafe fn cutscene_seek(handle: i32, seconds: f32) -> i32 {
        plain("cutscene_seek", &[I32(handle), F32(seconds)])
    }
    pub unsafe fn cutscene_playing(handle: i32) -> i32 {
        plain("cutscene_playing", &[I32(handle)])
    }
    pub unsafe fn sound_play_at(ptr: *const u8, n: usize, x: f32, y: f32, z: f32, volume: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("sound_play_at", unsafe { bytes(ptr, n) }, &[F32(x), F32(y), F32(z), F32(volume)])
    }
    pub unsafe fn sound_group_volume(ptr: *const u8, n: usize) -> f32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(name)?;
            x.call("sound_group_volume", &[at, len(name.len())])?.f32()
        })
        .unwrap_or(-1.0)
    }
    pub unsafe fn sound_group_set_volume(ptr: *const u8, n: usize, volume: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("sound_group_set_volume", unsafe { bytes(ptr, n) }, &[F32(volume)])
    }
    pub unsafe fn scene_unload(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("scene_unload", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn pack_load(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("pack_load", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn pack_unload(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("pack_unload", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn pack_progress(ptr: *const u8, n: usize) -> f32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(name)?;
            x.call("pack_progress", &[at, len(name.len())])?.f32()
        })
        .unwrap_or(-1.0)
    }
    pub unsafe fn scene_load_progress() -> f32 {
        run(|x| x.call("scene_load_progress", &[])?.f32()).unwrap_or(-1.0)
    }
    pub unsafe fn added_scene(index: i32, field: i32, out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("added_scene", &[I32(index), I32(field), room, len(cap)])?.i32()?;
            let got = if index < 0 { 0 } else { usize::try_from(full).unwrap_or(0).min(cap) };
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn object_of(reference: i32) -> i32 {
        plain("object_of", &[I32(reference)])
    }
    pub unsafe fn component_get(handle: i32, c_ptr: *const u8, c_len: usize, f_ptr: *const u8, f_len: usize, out: *mut f32) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (component, field) = unsafe { (bytes(c_ptr, c_len), bytes(f_ptr, f_len)) };
        let (found, data) = run(|x| {
            let c = x.put(component)?;
            let f = x.put(field)?;
            let (found, data) = with_out::<f32>("component_get", &[I32(handle), c, len(component.len()), f, len(field.len())], 3, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 3 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    pub unsafe fn component_set(handle: i32, c_ptr: *const u8, c_len: usize, f_ptr: *const u8, f_len: usize, value: *const f32) -> i32 {
        // SAFETY: the safe wrappers pass live slices and 3 readable f32.
        let (component, field, value) = unsafe { (bytes(c_ptr, c_len), bytes(f_ptr, f_len), numbers(value, 3)) };
        run(|x| {
            let c = x.put(component)?;
            let f = x.put(field)?;
            let v = x.put(&value)?;
            x.call("component_set", &[I32(handle), c, len(component.len()), f, len(field.len()), v])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn lighting_get(f_ptr: *const u8, f_len: usize, out: *mut f32) -> i32 {
        // SAFETY: the safe wrapper passes a live slice.
        let field = unsafe { bytes(f_ptr, f_len) };
        let (found, data) = run(|x| {
            let f = x.put(field)?;
            let (found, data) = with_out::<f32>("lighting_get", &[f, len(field.len())], 3, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 3 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    pub unsafe fn lighting_set(f_ptr: *const u8, f_len: usize, value: *const f32) -> i32 {
        // SAFETY: the safe wrapper passes a live slice and 3 readable f32.
        let (field, value) = unsafe { (bytes(f_ptr, f_len), numbers(value, 3)) };
        run(|x| {
            let f = x.put(field)?;
            let v = x.put(&value)?;
            x.call("lighting_set", &[f, len(field.len()), v])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn transform_get_of(handle: i32, out: *mut f32) {
        let data = run(|x| with_out::<f32>("transform_get_of", &[I32(handle)], 9, x).map(|(_, d)| d)).unwrap_or_default();
        // SAFETY: callers pass room for 9 f32.
        unsafe { numbers_out(out, &data) }
    }
    pub unsafe fn transform_set_of(handle: i32, ptr: *const f32) {
        // SAFETY: callers pass 9 readable f32.
        let data = unsafe { numbers(ptr, 9) };
        run(|x| {
            let at = x.put(&data)?;
            x.call("transform_set_of", &[I32(handle), at])
        });
    }
    pub unsafe fn parent_of(handle: i32) -> i32 {
        plain("parent_of", &[I32(handle)])
    }
    pub unsafe fn child_count(handle: i32) -> i32 {
        plain("child_count", &[I32(handle)])
    }
    pub unsafe fn child_of(handle: i32, index: i32) -> i32 {
        plain("child_of", &[I32(handle), I32(index)])
    }
    pub unsafe fn world_transform_of(handle: i32, out: *mut f32) -> i32 {
        // SAFETY: callers pass room for 9 f32.
        unsafe { world_numbers("world_transform_of", handle, out) }
    }
    pub unsafe fn world_axes_of(handle: i32, out: *mut f32) -> i32 {
        // SAFETY: callers pass room for 9 f32.
        unsafe { world_numbers("world_axes_of", handle, out) }
    }
    /// Nine numbers about the object `handle` from the host function `name`, and its answer.
    ///
    /// # Safety
    /// `out` points to room for 9 `f32`.
    unsafe fn world_numbers(name: &'static str, handle: i32, out: *mut f32) -> i32 {
        let (found, data) = run(|x| {
            let (found, data) = with_out::<f32>(name, &[I32(handle)], 9, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 9 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    pub unsafe fn world_place_of(handle: i32, ptr: *const f32) -> i32 {
        // SAFETY: callers pass 6 readable f32.
        let data = unsafe { numbers(ptr, 6) };
        run(|x| {
            let at = x.put(&data)?;
            x.call("world_place_of", &[I32(handle), at])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn position_get_of(handle: i32, out: *mut f64) {
        let data = run(|x| with_out::<f64>("position_get_of", &[I32(handle)], 3, x).map(|(_, d)| d)).unwrap_or_default();
        // SAFETY: callers pass room for 3 f64.
        unsafe { numbers_out(out, &data) }
    }
    pub unsafe fn position_set_of(handle: i32, ptr: *const f64) {
        // SAFETY: callers pass 3 readable f64.
        let data = unsafe { numbers(ptr, 3) };
        run(|x| {
            let at = x.put(&data)?;
            x.call("position_set_of", &[I32(handle), at])
        });
    }
    pub unsafe fn spawn(ptr: *const u8, n: usize, x: f32, y: f32, z: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("spawn", unsafe { bytes(ptr, n) }, &[F32(x), F32(y), F32(z)])
    }
    pub unsafe fn destroy(handle: i32) -> i32 {
        plain("destroy", &[I32(handle)])
    }
    pub unsafe fn send(handle: i32, ptr: *const u8, n: usize, value: f32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(name)?;
            x.call("send", &[I32(handle), at, len(name.len()), F32(value)])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn message_name(out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("message_name", &[room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn pad_connected() -> i32 {
        plain("pad_connected", &[])
    }
    pub unsafe fn apply_impulse(handle: i32, x: f32, y: f32, z: f32) -> i32 {
        plain("apply_impulse", &[I32(handle), F32(x), F32(y), F32(z)])
    }
    pub unsafe fn character_walk(handle: i32, x: f32, y: f32, z: f32) -> i32 {
        plain("character_walk", &[I32(handle), F32(x), F32(y), F32(z)])
    }
    pub unsafe fn action(ptr: *const u8, n: usize) -> f32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(name)?;
            x.call("action", &[at, len(name.len())])?.f32()
        })
        .unwrap_or(0.0)
    }
    pub unsafe fn action_state(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("action_state", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn character_jump(handle: i32, speed: f32) -> i32 {
        plain("character_jump", &[I32(handle), F32(speed)])
    }
    pub unsafe fn character_drop_through(handle: i32, seconds: f32) -> i32 {
        plain("character_drop_through", &[I32(handle), F32(seconds)])
    }
    pub unsafe fn character_grounded(handle: i32) -> i32 {
        plain("character_grounded", &[I32(handle)])
    }
    pub unsafe fn character_velocity(handle: i32, out: *mut f32) -> i32 {
        let (found, data) = run(|x| {
            let (found, data) = with_out::<f32>("character_velocity", &[I32(handle)], 3, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 3 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    pub unsafe fn character_set_velocity(handle: i32, x: f32, y: f32, z: f32) -> i32 {
        plain("character_set_velocity", &[I32(handle), F32(x), F32(y), F32(z)])
    }
    pub unsafe fn character_push(handle: i32, x: f32, y: f32, z: f32) -> i32 {
        plain("character_push", &[I32(handle), F32(x), F32(y), F32(z)])
    }
    pub unsafe fn nav_path(args: *const f32, out: *mut u8, cap: i32) -> i32 {
        // SAFETY: callers pass 6 readable f32 and room for `cap` corners of 12 bytes.
        unsafe { gather("nav_path", [&[], &[]], args, 6, out, cap, 12) }
    }
    pub unsafe fn nav_move_to(handle: i32, x: f32, y: f32, z: f32) -> i32 {
        plain("nav_move_to", &[I32(handle), F32(x), F32(y), F32(z)])
    }
    pub unsafe fn nav_stop(handle: i32) -> i32 {
        plain("nav_stop", &[I32(handle)])
    }
    pub unsafe fn nav_status(handle: i32) -> i32 {
        plain("nav_status", &[I32(handle)])
    }
    pub unsafe fn set_velocity(handle: i32, x: f32, y: f32, z: f32) -> i32 {
        plain("set_velocity", &[I32(handle), F32(x), F32(y), F32(z)])
    }
    pub unsafe fn velocity_of(handle: i32, out: *mut f32) -> i32 {
        let (found, data) = run(|x| {
            let (found, data) = with_out::<f32>("velocity_of", &[I32(handle)], 3, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 3 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    pub unsafe fn spline_sample(handle: i32, distance: f32, out: *mut f32) -> i32 {
        let (found, data) = run(|x| {
            let (found, data) = with_out::<f32>("spline_sample", &[I32(handle), F32(distance)], 10, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 10 f32.
        unsafe { numbers_out(out, &data) }
        found
    }
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn raycast(ox: f32, oy: f32, oz: f32, dx: f32, dy: f32, dz: f32, max: f32, out: *mut f32) -> i32 {
        let (handle, data) = run(|x| {
            let (handle, data) = with_out::<f32>("raycast", &[F32(ox), F32(oy), F32(oz), F32(dx), F32(dy), F32(dz), F32(max)], 4, x)?;
            Some((handle.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 4 f32.
        unsafe { numbers_out(out, &data) }
        handle
    }
    pub unsafe fn sweep(args: *const f32, out: *mut f32) -> i32 {
        // SAFETY: callers pass 8 readable f32.
        let given = unsafe { numbers(args, 8) };
        let (handle, data) = run(|x| {
            let at = x.put(&given)?;
            let (handle, data) = with_out::<f32>("sweep", &[at], 4, x)?;
            Some((handle.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 4 f32.
        unsafe { numbers_out(out, &data) }
        handle
    }
    /// A query with `n` numbers in, writing up to `cap` items of `size` bytes: how many there are.
    ///
    /// # Safety
    /// `args` points to `n` readable f32 and `out` to room for `cap` items of `size` bytes.
    unsafe fn gather(name: &'static str, around: [&[crate::native::Value]; 2], args: *const f32, n: usize, out: *mut u8, cap: i32, size: usize) -> i32 {
        // SAFETY: the caller promises `n` readable f32.
        let given = unsafe { numbers(args, n) };
        let room_for = usize::try_from(cap).unwrap_or(0) * size;
        let (total, data) = run(|x| {
            let at = x.put(&given)?;
            let room = x.room(room_for)?;
            let mut all = around[0].to_vec();
            all.push(at);
            all.extend_from_slice(around[1]);
            all.extend([room, I32(cap)]);
            let total = x.call(name, &all)?.i32()?;
            let got = usize::try_from(total).unwrap_or(0).min(usize::try_from(cap).unwrap_or(0)) * size;
            Some((total, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: the caller promises room for `cap` items of `size` bytes, and `data` is no more.
        unsafe { bytes_out(out, room_for, &data) }
        total
    }
    pub unsafe fn overlap(kind: i32, layers: i32, args: *const f32, out: *mut u8, cap: i32) -> i32 {
        // SAFETY: callers pass 9 readable f32 and room for `cap` handles.
        unsafe { gather("overlap", [&[I32(kind), I32(layers)], &[]], args, 9, out, cap, 4) }
    }
    pub unsafe fn raycast_all(args: *const f32, layers: i32, out: *mut u8, cap: i32) -> i32 {
        // SAFETY: callers pass 8 readable f32 and room for `cap` hits of 20 bytes.
        unsafe { gather("raycast_all", [&[], &[I32(layers)]], args, 8, out, cap, 20) }
    }
    pub unsafe fn layer_of(handle: i32) -> i32 {
        plain("layer_of", &[I32(handle)])
    }
    pub unsafe fn layer_set(handle: i32, layer: i32) -> i32 {
        plain("layer_set", &[I32(handle), I32(layer)])
    }
    pub unsafe fn active_of(handle: i32) -> i32 {
        plain("active_of", &[I32(handle)])
    }
    pub unsafe fn active_in_world(handle: i32) -> i32 {
        plain("active_in_world", &[I32(handle)])
    }
    pub unsafe fn active_set(handle: i32, on: i32) -> i32 {
        plain("active_set", &[I32(handle), I32(on)])
    }
    pub unsafe fn sprite_image(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        numbers_then_text("sprite_image", &[I32(handle)], unsafe { bytes(ptr, n) })
    }
    pub unsafe fn layer_named(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        run(|x| {
            let text = unsafe { bytes(ptr, n) };
            let at = x.put(text)?;
            x.call("layer_named", &[at, len(text.len())])?.i32()
        })
        .unwrap_or(-1)
    }
    pub unsafe fn layer_name(layer: i32, out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("layer_name", &[I32(layer), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn text_get(key_ptr: *const u8, key_len: usize, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let key = unsafe { bytes(key_ptr, key_len) };
        let (full, data) = run(|x| {
            let at = x.put(key)?;
            let room = x.room(cap)?;
            let full = x.call("text_get", &[at, len(key.len()), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn text_count(key_ptr: *const u8, key_len: usize, count: i32, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let key = unsafe { bytes(key_ptr, key_len) };
        let (full, data) = run(|x| {
            let at = x.put(key)?;
            let room = x.room(cap)?;
            let full = x.call("text_count", &[at, len(key.len()), I32(count), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn language_get(out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("language_get", &[room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn language_at(index: i32, out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("language_at", &[I32(index), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn language_set(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let code = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(code)?;
            x.call("language_set", &[at, len(code.len())])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn save_slot(name_ptr: *const u8, name_len: usize, label_ptr: *const u8, label_len: usize, flags: i32) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let (name, label) = unsafe { (bytes(name_ptr, name_len), bytes(label_ptr, label_len)) };
        run(|x| {
            let name_at = x.put(name)?;
            let label_at = x.put(label)?;
            x.call("save_slot", &[name_at, len(name.len()), label_at, len(label.len()), I32(flags)])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn load_slot(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("load_slot", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn delete_slot(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("delete_slot", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn list_slots(index: i32, field: i32, out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("list_slots", &[I32(index), I32(field), room, len(cap)])?.i32()?;
            let got = if index < 0 { 0 } else { usize::try_from(full).unwrap_or(0).min(cap) };
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn layer_mask(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let text = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(text)?;
            x.call("layer_mask", &[at, len(text.len())])?.i32()
        })
        .unwrap_or(-1)
    }
    pub unsafe fn pad_axis(index: i32) -> f32 {
        run(|x| x.call("pad_axis", &[I32(index)])?.f32()).unwrap_or(0.0)
    }
    pub unsafe fn pad_button(index: i32) -> i32 {
        plain("pad_button", &[I32(index)])
    }
    pub unsafe fn pad_can_vibrate() -> i32 {
        plain("pad_can_vibrate", &[])
    }
    pub unsafe fn pad_vibrate(strong: f32, weak: f32, seconds: f32) -> i32 {
        plain("pad_vibrate", &[F32(strong), F32(weak), F32(seconds)])
    }
    /// `draw`'s numbers after its kind, in order.
    pub fn draw(kind: i32, numbers: [f32; 11]) -> i32 {
        let args: Vec<_> = std::iter::once(I32(kind)).chain(numbers.map(F32)).collect();
        plain("draw", &args)
    }
    /// `draw_text`'s text and its numbers after it, in order.
    pub fn draw_text(text: &str, numbers: [f32; 7]) -> i32 {
        text_call("draw_text", text.as_bytes(), &numbers.map(F32))
    }
    pub unsafe fn touch_count() -> i32 {
        plain("touch_count", &[])
    }
    pub unsafe fn touch_point(index: i32, out: *mut f32) -> i32 {
        let (id, data) = run(|x| {
            let (id, data) = with_out::<f32>("touch_point", &[I32(index)], 2, x)?;
            Some((id.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 2 f32.
        unsafe { numbers_out(out, &data) };
        id
    }
    pub unsafe fn gesture(kind: i32) -> f32 {
        run(|x| x.call("gesture", &[I32(kind)])?.f32()).unwrap_or(0.0)
    }
    pub unsafe fn gesture_at(out: *mut f32) -> i32 {
        let (found, data) = run(|x| {
            let (found, data) = with_out::<f32>("gesture_at", &[], 2, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for 2 f32.
        unsafe { numbers_out(out, &data) };
        found
    }
    pub unsafe fn binding_listen(ptr: *const u8, n: usize, slot: i32) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("binding_listen", unsafe { bytes(ptr, n) }, &[I32(slot)])
    }
    pub unsafe fn binding_cancel() -> i32 {
        plain("binding_cancel", &[])
    }
    pub unsafe fn binding_listening() -> i32 {
        plain("binding_listening", &[])
    }
    pub unsafe fn binding_reset(ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        text_call("binding_reset", unsafe { bytes(ptr, n) }, &[])
    }
    pub unsafe fn binding_get(ptr: *const u8, n: usize, index: i32, readable: i32, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        let (full, data) = run(|x| {
            let at = x.put(name)?;
            let room = x.room(cap)?;
            let full = x.call("binding_get", &[at, len(name.len()), I32(index), I32(readable), room, len(cap)])?.i32()?;
            let got = if index < 0 { 0 } else { usize::try_from(full).unwrap_or(0).min(cap) };
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn binding_conflicts(ptr: *const u8, n: usize, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        let (full, data) = run(|x| {
            let at = x.put(name)?;
            let room = x.room(cap)?;
            let full = x.call("binding_conflicts", &[at, len(name.len()), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: callers pass `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }
    pub unsafe fn state_get(scope: i32, handle: i32, ptr: *const u8, n: usize, out: *mut f64) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        let (set, data) = run(|x| {
            let at = x.put(name)?;
            let (set, data) = with_out::<f64>("state_get", &[I32(scope), I32(handle), at, len(name.len())], 1, x)?;
            Some((set.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: callers pass room for one f64.
        unsafe { numbers_out(out, &data) }
        set
    }
    pub unsafe fn state_set(scope: i32, handle: i32, ptr: *const u8, n: usize, value: f64) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        let name = unsafe { bytes(ptr, n) };
        run(|x| {
            let at = x.put(name)?;
            x.call("state_set", &[I32(scope), I32(handle), at, len(name.len()), F64(value)])?.i32()
        })
        .unwrap_or(0)
    }
    pub unsafe fn game_end(won: i32) -> i32 {
        plain("game_end", &[I32(won)])
    }
    pub unsafe fn input_map_set(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        // The host takes the object first, then the map's name.
        numbers_then_text("input_map_set", &[I32(handle)], unsafe { bytes(ptr, n) })
    }
    pub unsafe fn script_component(handle: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        numbers_then_text("script_component", &[I32(handle)], unsafe { bytes(ptr, n) })
    }
    pub unsafe fn component_is(handle: i32, script: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        numbers_then_text("component_is", &[I32(handle), I32(script)], unsafe { bytes(ptr, n) })
    }
    pub unsafe fn component_count(handle: i32) -> i32 {
        plain("component_count", &[I32(handle)])
    }
    pub unsafe fn picture_refresh(handle: i32) -> i32 {
        plain("picture_refresh", &[I32(handle)])
    }
    pub unsafe fn self_component() -> i32 {
        plain("self_component", &[])
    }
    pub unsafe fn event_subscribe(handle: i32, script: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        numbers_then_text("event_subscribe", &[I32(handle), I32(script)], unsafe { bytes(ptr, n) })
    }
    pub unsafe fn event_unsubscribe(handle: i32, script: i32, ptr: *const u8, n: usize) -> i32 {
        // SAFETY: the safe wrappers pass a live slice.
        numbers_then_text("event_unsubscribe", &[I32(handle), I32(script)], unsafe { bytes(ptr, n) })
    }
    pub unsafe fn event_source() -> i32 {
        plain("event_source", &[])
    }
    pub unsafe fn event_source_component() -> i32 {
        plain("event_source_component", &[])
    }

    /// Texts go into the exchange memory first, and the values list where they went; then the
    /// outputs' places, as `prefilled` asks for them. The answer and the places as written.
    pub fn call_function(handle: i32, script: i32, name: &[u8], values: &[super::EventSlot<'_>], prefilled: &[u8]) -> (i32, Vec<u8>) {
        run(|x| {
            let at = x.put(name)?;
            let listed = put_event(x, values)?;
            let list = x.put(&listed)?;
            let out = x.put(prefilled)?;
            let wanted = len(prefilled.len() / 16);
            let answer = x.call("call_function", &[I32(handle), I32(script), at, len(name.len()), list, len(values.len()), out, wanted])?.i32()?;
            Some((answer, x.get(out, prefilled.len())?))
        })
        .unwrap_or((0, Vec::new()))
    }
    pub unsafe fn call_text(index: i32, out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("call_text", &[I32(index), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        if !out.is_null() {
            // SAFETY: the safe wrapper passes `cap` writable bytes at `out`; `data` is at most `cap` long.
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len()) };
        }
        full
    }
    pub fn call_return(values: &[super::EventSlot<'_>]) -> i32 {
        run(|x| {
            let listed = put_event(x, values)?;
            let list = x.put(&listed)?;
            x.call("call_return", &[list, len(values.len())])?.i32()
        })
        .unwrap_or(0)
    }

    /// The list `event_send` reads, its texts put in the exchange memory first.
    fn put_event(x: &mut Exchange, values: &[super::EventSlot<'_>]) -> Option<Vec<u8>> {
        let mut places = Vec::new();
        for value in values {
            if let super::EventSlot::Text(text) = value {
                let crate::native::Value::I32(place) = x.put(text.as_bytes())? else { return None };
                places.push(u32::try_from(place).ok()?);
            }
        }
        let mut places = places.into_iter();
        super::encode_event(values, |_| places.next())
    }

    /// Texts go into the exchange memory first, and the values list where they went.
    pub fn event_send(handle: i32, name: &[u8], values: &[super::EventSlot<'_>]) -> i32 {
        event_send_to(handle, None, name, values)
    }

    /// [`event_send`], to one script of the object when `script` is given.
    pub fn event_send_to(handle: i32, script: Option<i32>, name: &[u8], values: &[super::EventSlot<'_>]) -> i32 {
        run(|x| {
            let at = x.put(name)?;
            let mut places = Vec::new();
            for value in values {
                if let super::EventSlot::Text(text) = value {
                    let crate::native::Value::I32(place) = x.put(text.as_bytes())? else { return None };
                    places.push(u32::try_from(place).ok()?);
                }
            }
            let mut places = places.into_iter();
            let listed = super::encode_event(values, |_| places.next())?;
            let list = x.put(&listed)?;
            match script {
                Some(script) => x.call("event_send_to", &[I32(handle), I32(script), at, len(name.len()), list, len(values.len())])?.i32(),
                None => x.call("event_send", &[I32(handle), at, len(name.len()), list, len(values.len())])?.i32(),
            }
        })
        .unwrap_or(0)
    }
    pub unsafe fn event_number(index: i32) -> f32 {
        run(|x| x.call("event_number", &[I32(index)])?.f32()).unwrap_or(0.0)
    }
    pub unsafe fn event_whole(index: i32) -> i32 {
        plain("event_whole", &[I32(index)])
    }
    pub unsafe fn event_flag(index: i32) -> i32 {
        plain("event_flag", &[I32(index)])
    }
    pub unsafe fn event_vector(index: i32, part: i32) -> f32 {
        run(|x| x.call("event_vector", &[I32(index), I32(part)])?.f32()).unwrap_or(0.0)
    }
    pub unsafe fn event_object(index: i32) -> i32 {
        plain("event_object", &[I32(index)])
    }
    pub unsafe fn event_text(index: i32, out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let room = x.room(cap)?;
            let full = x.call("event_text", &[I32(index), room, len(cap)])?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((0, Vec::new()));
        if !out.is_null() {
            // SAFETY: the safe wrapper passes `cap` writable bytes at `out`; `data` is at most `cap` long.
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len()) };
        }
        full
    }
    /// A data import's texts (the file's path, the field's name, a key) put in the exchange memory,
    /// each as a pointer and a length, then `extra`.
    fn data_args(x: &mut Exchange, texts: &[&[u8]], extra: &[crate::native::Value]) -> Option<Vec<crate::native::Value>> {
        let mut args = Vec::new();
        for text in texts {
            let at = x.put(text)?;
            args.extend([at, len(text.len())]);
        }
        args.extend_from_slice(extra);
        Some(args)
    }

    /// A data import that writes three numbers; returns whether it found them (0 without a host).
    ///
    /// # Safety
    /// `out` points to room for 3 f32.
    unsafe fn data_numbers(name: &'static str, texts: &[&[u8]], extra: &[crate::native::Value], out: *mut f32) -> i32 {
        let (found, data) = run(|x| {
            let args = data_args(x, texts, extra)?;
            let (found, data) = with_out::<f32>(name, &args, 3, x)?;
            Some((found.i32()?, data))
        })
        .unwrap_or((0, Vec::new()));
        // SAFETY: the caller promises room for 3 f32.
        unsafe { numbers_out(out, &data) }
        found
    }

    /// A data import that copies a text; returns its whole length (-1 for none, or without a host).
    ///
    /// # Safety
    /// `out` points to `cap` writable bytes (any pointer when `cap` is 0).
    unsafe fn data_text_call(name: &'static str, texts: &[&[u8]], extra: &[crate::native::Value], out: *mut u8, cap: usize) -> i32 {
        let (full, data) = run(|x| {
            let mut args = data_args(x, texts, extra)?;
            let room = x.room(cap)?;
            args.extend([room, len(cap)]);
            let full = x.call(name, &args)?.i32()?;
            let got = usize::try_from(full).unwrap_or(0).min(cap);
            Some((full, x.get(room, got)?))
        })
        .unwrap_or((-1, Vec::new()));
        // SAFETY: the caller promises `cap` writable bytes at `out`.
        unsafe { bytes_out(out, cap, &data) }
        full
    }

    pub unsafe fn data_get(f: *const u8, fl: usize, n: *const u8, nl: usize, out: *mut f32) -> i32 {
        // SAFETY: the safe wrappers pass live slices and room for 3 f32.
        unsafe { data_numbers("data_get", &[bytes(f, fl), bytes(n, nl)], &[], out) }
    }
    pub unsafe fn data_text(f: *const u8, fl: usize, n: *const u8, nl: usize, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass live slices and `cap` writable bytes at `out`.
        unsafe { data_text_call("data_text", &[bytes(f, fl), bytes(n, nl)], &[], out, cap) }
    }
    pub unsafe fn data_len(f: *const u8, fl: usize, n: *const u8, nl: usize) -> i32 {
        // SAFETY: the safe wrappers pass live slices.
        let texts = unsafe { [bytes(f, fl), bytes(n, nl)] };
        run(|x| {
            let args = data_args(x, &texts, &[])?;
            x.call("data_len", &args)?.i32()
        })
        .unwrap_or(-1)
    }
    pub unsafe fn data_item(f: *const u8, fl: usize, n: *const u8, nl: usize, index: i32, out: *mut f32) -> i32 {
        // SAFETY: the safe wrappers pass live slices and room for 3 f32.
        unsafe { data_numbers("data_item", &[bytes(f, fl), bytes(n, nl)], &[I32(index)], out) }
    }
    pub unsafe fn data_item_text(f: *const u8, fl: usize, n: *const u8, nl: usize, index: i32, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass live slices and `cap` writable bytes at `out`.
        unsafe { data_text_call("data_item_text", &[bytes(f, fl), bytes(n, nl)], &[I32(index)], out, cap) }
    }
    pub unsafe fn data_key(f: *const u8, fl: usize, n: *const u8, nl: usize, index: i32, out: *mut u8, cap: usize) -> i32 {
        // SAFETY: the safe wrappers pass live slices and `cap` writable bytes at `out`.
        unsafe { data_text_call("data_key", &[bytes(f, fl), bytes(n, nl)], &[I32(index)], out, cap) }
    }
    pub unsafe fn data_entry(f: *const u8, fl: usize, n: *const u8, nl: usize, k: *const u8, kl: usize, out: *mut f32) -> i32 {
        // SAFETY: the safe wrappers pass live slices and room for 3 f32.
        unsafe { data_numbers("data_entry", &[bytes(f, fl), bytes(n, nl), bytes(k, kl)], &[], out) }
    }
    pub unsafe fn data_entry_text_of(texts: [(*const u8, usize); 3], out: *mut u8, cap: usize) -> i32 {
        let [(f, fl), (n, nl), (k, kl)] = texts;
        // SAFETY: the safe wrappers pass live slices and `cap` writable bytes at `out`.
        unsafe { data_text_call("data_entry_text", &[bytes(f, fl), bytes(n, nl), bytes(k, kl)], &[], out, cap) }
    }
}

/// The bridge to the host while a native script runs: set by [`with_bridge`] around each call.
#[cfg(not(target_arch = "wasm32"))]
mod bridge {
    use std::cell::Cell;

    use crate::native::{Bridge, Value};

    thread_local! {
        static CURRENT: Cell<Option<*mut (dyn Bridge + 'static)>> = const { Cell::new(None) };
    }

    /// Runs `f` with `bridge` as the host of every import it makes on this thread.
    pub fn with_bridge<R>(bridge: &mut dyn Bridge, f: impl FnOnce() -> R) -> R {
        // SAFETY: the pointer is only used by `run` on this thread while `f` runs, and `f` cannot
        // outlive `bridge`; the guard below takes it away again when `f` returns or unwinds, so the
        // erased lifetime is never relied on beyond `bridge`'s.
        let erased: *mut (dyn Bridge + 'static) = unsafe { std::mem::transmute::<*mut (dyn Bridge + '_), *mut (dyn Bridge + 'static)>(bridge) };
        struct Restore(Option<*mut (dyn Bridge + 'static)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.with(|c| c.set(self.0));
            }
        }
        let _restore = Restore(CURRENT.with(|c| c.replace(Some(erased))));
        f()
    }

    /// One import's use of the exchange memory: each value put or room taken comes after the last.
    pub struct Exchange<'a> {
        bridge: &'a mut dyn Bridge,
        next: u32,
    }

    impl Exchange<'_> {
        pub fn put(&mut self, bytes: &[u8]) -> Option<Value> {
            let at = self.room(bytes.len())?;
            let Value::I32(offset) = at else { return None };
            self.bridge.write(u32::try_from(offset).ok()?, bytes).then_some(at)
        }

        pub fn room(&mut self, n: usize) -> Option<Value> {
            let at = self.next;
            // Values start on 8-byte boundaries, as the host's numbers expect.
            let end = at.checked_add(u32::try_from(n).ok()?)?;
            self.next = end.checked_add(7)? & !7;
            Some(Value::I32(i32::try_from(at).ok()?))
        }

        pub fn get(&mut self, at: Value, n: usize) -> Option<Vec<u8>> {
            let Value::I32(offset) = at else { return None };
            let mut out = vec![0; n];
            self.bridge.read(u32::try_from(offset).ok()?, &mut out).then_some(out)
        }

        pub fn call(&mut self, name: &'static str, args: &[Value]) -> Option<Value> {
            self.bridge.call(name, args)
        }
    }

    /// Runs `f` against the current bridge; `None` without one, or when a call failed.
    pub fn run<R>(f: impl FnOnce(&mut Exchange<'_>) -> Option<R>) -> Option<R> {
        let current = CURRENT.with(Cell::get)?;
        // SAFETY: `with_bridge` set the pointer from a live `&mut dyn Bridge` on this thread and
        // clears it before that borrow ends. A host call may run another script's function
        // (`call_function`): that script runs under a bridge of its own, set and taken away again
        // by its own `with_bridge` within the call, and the host never runs this script again in
        // it, so no other reference to this bridge is in use while this one is.
        let bridge = unsafe { &mut *current };
        f(&mut Exchange { bridge, next: 0 })
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use bridge::with_bridge;

pub(crate) fn log(text: &str) {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `text`, which outlives the call; the host only reads.
    unsafe { raw::log(text.as_ptr(), text.len()) }
}

pub(crate) fn transform_get() -> [f32; 9] {
    if let Some(values) = crate::batch::transform() {
        return values;
    }
    crate::batch::sync();
    let mut values = [0.0f32; 9];
    // SAFETY: `values` is 9 writable f32, exactly what the host writes.
    unsafe { raw::transform_get(values.as_mut_ptr()) }
    values
}

pub(crate) fn transform_set(values: &[f32; 9]) {
    if crate::batch::set_transform(values) {
        return;
    }
    crate::batch::sync();
    // SAFETY: `values` is 9 readable f32, exactly what the host reads.
    unsafe { raw::transform_set(values.as_ptr()) }
}

pub(crate) fn property(name: &str) -> f32 {
    crate::batch::property(name, || {
        crate::batch::sync();
        // SAFETY: the pointer and length describe `name`; the host only reads.
        unsafe { raw::property(name.as_ptr(), name.len()) }
    })
}

pub(crate) fn property_whole(name: &str) -> i32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::property_whole(name.as_ptr(), name.len()) }
}

pub(crate) fn property_vector(name: &str) -> Option<[f32; 3]> {
    crate::batch::sync();
    let mut out = [0.0f32; 3];
    // SAFETY: the pointer and length describe `name`; `out` is 3 writable f32, what the host writes.
    let found = unsafe { raw::property_vector(name.as_ptr(), name.len(), out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn property_text(name: &str) -> String {
    crate::batch::sync();
    // SAFETY: a null pointer with no room only asks for the length.
    let len = unsafe { raw::property_text(name.as_ptr(), name.len(), std::ptr::null_mut(), 0) };
    let mut bytes = vec![0u8; usize::try_from(len).unwrap_or(0)];
    // SAFETY: `bytes` has exactly `len` writable bytes, at most what the host writes.
    unsafe { raw::property_text(name.as_ptr(), name.len(), bytes.as_mut_ptr(), bytes.len()) };
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn property_object(name: &str) -> i32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::property_object(name.as_ptr(), name.len()) }
}

pub(crate) fn property_set(name: &str, [x, y, z]: [f32; 3]) -> bool {
    crate::batch::sync();
    crate::batch::forget_properties();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::property_set(name.as_ptr(), name.len(), x, y, z) != 0 }
}

pub(crate) fn property_set_text(name: &str, text: &str) -> bool {
    crate::batch::sync();
    crate::batch::forget_properties();
    // SAFETY: both pointers and lengths describe `name` and `text`; the host only reads.
    unsafe { raw::property_set_text(name.as_ptr(), name.len(), text.as_ptr(), text.len()) != 0 }
}

pub(crate) fn time() -> f64 {
    crate::batch::time(|| {
        crate::batch::sync();
        // SAFETY: no arguments; the host returns a plain number.
        unsafe { raw::time() }
    })
}

pub(crate) fn key_down(name: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::key_down(name.as_ptr(), name.len()) != 0 }
}

pub(crate) fn pointer() -> Option<[f32; 2]> {
    crate::batch::sync();
    let mut xy = [0.0f32; 2];
    // SAFETY: `xy` is 2 writable f32, exactly what the host writes.
    let inside = unsafe { raw::pointer(xy.as_mut_ptr()) };
    (inside != 0).then_some(xy)
}

pub(crate) fn gravity() -> [f32; 3] {
    crate::batch::sync();
    let mut out = [0.0f32; 3];
    // SAFETY: `out` has room for the 3 f32 the host writes.
    unsafe { raw::gravity(out.as_mut_ptr()) };
    out
}

pub(crate) fn wheel() -> f32 {
    crate::batch::sync();
    // SAFETY: a plain number out.
    unsafe { raw::wheel() }
}

pub(crate) fn pointer_over_interface() -> bool {
    crate::batch::sync();
    // SAFETY: no arguments; a plain number out.
    unsafe { raw::pointer_over_interface() != 0 }
}

pub(crate) fn pointer_locked() -> bool {
    crate::batch::sync();
    // SAFETY: no arguments; a plain number out.
    unsafe { raw::pointer_locked() != 0 }
}

pub(crate) fn pointer_lock(on: bool) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::pointer_lock(i32::from(on)) != 0 }
}

pub(crate) fn pointer_motion() -> [f32; 2] {
    crate::batch::sync();
    let mut out = [0.0f32; 2];
    // SAFETY: `out` has room for the 2 f32 the host writes.
    unsafe { raw::pointer_motion(out.as_mut_ptr()) };
    out
}

pub(crate) fn mouse_down(button: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::mouse_down(button) != 0 }
}

pub(crate) fn self_handle() -> i32 {
    if let Some(handle) = crate::batch::own_handle() {
        return handle;
    }
    crate::batch::sync();
    // SAFETY: no arguments; the host returns a plain number.
    unsafe { raw::self_handle() }
}

pub(crate) fn find(name: &str) -> i32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::find(name.as_ptr(), name.len()) }
}

pub(crate) fn find_with(kind: &str, index: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `kind`; the host only reads.
    unsafe { raw::find_with(kind.as_ptr(), kind.len(), index) }
}

pub(crate) fn count_with(kind: &str) -> i32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `kind`; the host only reads.
    unsafe { raw::count_with(kind.as_ptr(), kind.len()) }
}

pub(crate) fn particles_play(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::particles_play(handle) != 0 }
}

pub(crate) fn particles_stop(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::particles_stop(handle) != 0 }
}

pub(crate) fn particles_burst(handle: i32, count: u32) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::particles_burst(handle, i32::try_from(count).unwrap_or(i32::MAX)) != 0 }
}

pub(crate) fn animation_play(handle: i32, clip: &str, fade: f32, looping: bool) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `clip`; the host only reads.
    unsafe { raw::animation_play(handle, clip.as_ptr(), clip.len(), fade, i32::from(looping)) != 0 }
}

pub(crate) fn animation_stop(handle: i32, fade: f32) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::animation_stop(handle, fade) != 0 }
}

pub(crate) fn animation_number(handle: i32, name: &str, value: f32) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::animation_number(handle, name.as_ptr(), name.len(), value) != 0 }
}

pub(crate) fn morph_set(handle: i32, name: &str, weight: f32) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::morph_set(handle, name.as_ptr(), name.len(), weight) != 0 }
}

pub(crate) fn morph_clear(handle: i32, name: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::morph_clear(handle, name.as_ptr(), name.len()) != 0 }
}

pub(crate) fn animation_flag(handle: i32, name: &str, value: bool) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::animation_flag(handle, name.as_ptr(), name.len(), i32::from(value)) != 0 }
}

pub(crate) fn animation_trigger(handle: i32, name: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::animation_trigger(handle, name.as_ptr(), name.len()) != 0 }
}

pub(crate) fn limb_weight(handle: i32, joint: &str, weight: f32) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `joint`; the host only reads.
    unsafe { raw::limb_weight(handle, joint.as_ptr(), joint.len(), weight) != 0 }
}

pub(crate) fn limb_target(handle: i32, joint: &str, target: i32) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `joint`; the host only reads.
    unsafe { raw::limb_target(handle, joint.as_ptr(), joint.len(), target) != 0 }
}

pub(crate) fn limp_set(handle: i32, limp: bool) -> bool {
    crate::batch::sync();
    // SAFETY: the host reads only the two numbers.
    unsafe { raw::limp_set(handle, i32::from(limp)) != 0 }
}

pub(crate) fn animation_state(handle: i32) -> Option<String> {
    crate::batch::sync();
    // SAFETY: a null pointer with no room only asks for the length.
    let len = unsafe { raw::animation_state(handle, std::ptr::null_mut(), 0) };
    let len = usize::try_from(len).ok()?;
    let mut bytes = vec![0u8; len];
    // SAFETY: `bytes` has exactly `len` writable bytes, at most what the host writes.
    unsafe { raw::animation_state(handle, bytes.as_mut_ptr(), bytes.len()) };
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn joint_transform(handle: i32, joint: &str) -> Option<[f32; 9]> {
    crate::batch::sync();
    let mut out = [0.0f32; 9];
    // SAFETY: the pointer and length describe `joint`; `out` is 9 writable f32, what the host writes.
    let found = unsafe { raw::joint_transform(handle, joint.as_ptr(), joint.len(), out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn tree_number(handle: i32, name: &str) -> f64 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::tree_number(handle, name.as_ptr(), name.len()) }
}

pub(crate) fn tree_vector(handle: i32, name: &str) -> Option<[f32; 3]> {
    crate::batch::sync();
    let mut out = [0.0f32; 3];
    // SAFETY: the pointer and length describe `name`; `out` is 3 writable f32, what the host writes.
    let found = unsafe { raw::tree_vector(handle, name.as_ptr(), name.len(), out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn tree_object(handle: i32, name: &str) -> i32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::tree_object(handle, name.as_ptr(), name.len()) }
}

pub(crate) fn tree_set_number(handle: i32, name: &str, value: f64) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::tree_set_number(handle, name.as_ptr(), name.len(), value) != 0 }
}

pub(crate) fn tree_set_vector(handle: i32, name: &str, [x, y, z]: [f32; 3]) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::tree_set_vector(handle, name.as_ptr(), name.len(), x, y, z) != 0 }
}

pub(crate) fn tree_set_object(handle: i32, name: &str, target: i32) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::tree_set_object(handle, name.as_ptr(), name.len(), target) != 0 }
}

pub(crate) fn tree_text(handle: i32, name: &str) -> Option<String> {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; a null pointer with no room only asks for the length.
    let len = unsafe { raw::tree_text(handle, name.as_ptr(), name.len(), std::ptr::null_mut(), 0) };
    let len = usize::try_from(len).ok()?;
    let mut bytes = vec![0u8; len];
    // SAFETY: `bytes` has exactly `len` writable bytes, at most what the host writes.
    unsafe { raw::tree_text(handle, name.as_ptr(), name.len(), bytes.as_mut_ptr(), bytes.len()) };
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn tree_set_text(handle: i32, name: &str, text: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointers and lengths describe `name` and `text`; the host only reads.
    unsafe { raw::tree_set_text(handle, name.as_ptr(), name.len(), text.as_ptr(), text.len()) != 0 }
}

/// An item of a list tree value as the host lists it: a kind and three words, a text's bytes
/// read apart.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TreeSlot {
    Number(f32),
    Whole(i32),
    Flag(bool),
    Vector([f32; 3]),
    Text(String),
    Object(i32),
}

pub(crate) fn tree_list(handle: i32, name: &str) -> Option<Vec<TreeSlot>> {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    let count = unsafe { raw::tree_list_len(handle, name.as_ptr(), name.len()) };
    let count = usize::try_from(count).ok()?;
    let mut items = Vec::with_capacity(count);
    for i in 0..count {
        let index = i32::try_from(i).ok()?;
        let mut slot = [0u8; 16];
        // SAFETY: the pointer and length describe `name`; `slot` is the 16 bytes the host writes.
        let found = unsafe { raw::tree_list_get(handle, name.as_ptr(), name.len(), index, slot.as_mut_ptr()) };
        if found == 0 {
            break;
        }
        items.push(tree_slot(&slot, |bytes| {
            // SAFETY: the pointer and length describe `name`; `bytes` has room for the text's length the host gave.
            unsafe { raw::tree_list_text(handle, name.as_ptr(), name.len(), index, bytes.as_mut_ptr(), bytes.len()) };
        }));
    }
    Some(items)
}

/// One value of a tree's list or map from the 16 bytes the host wrote; `text` fills a text's bytes.
fn tree_slot(slot: &[u8; 16], text: impl FnOnce(&mut [u8])) -> TreeSlot {
    let word = |k: usize| u32::from_le_bytes([slot[4 * k], slot[4 * k + 1], slot[4 * k + 2], slot[4 * k + 3]]);
    match word(0) {
        0 => TreeSlot::Number(f32::from_bits(word(1))),
        1 => TreeSlot::Whole(word(1) as i32),
        2 => TreeSlot::Flag(word(1) != 0),
        3 => TreeSlot::Vector([f32::from_bits(word(1)), f32::from_bits(word(2)), f32::from_bits(word(3))]),
        4 => {
            let mut bytes = vec![0u8; word(1) as usize];
            text(&mut bytes);
            TreeSlot::Text(String::from_utf8_lossy(&bytes).into_owned())
        }
        _ => TreeSlot::Object(word(1) as i32),
    }
}

/// The keys and values of the map tree value `name`, in the keys' order; `None` when there is no
/// such map.
pub(crate) fn tree_map(handle: i32, name: &str) -> Option<Vec<(String, TreeSlot)>> {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    let count = unsafe { raw::tree_map_count(handle, name.as_ptr(), name.len()) };
    let count = usize::try_from(count).ok()?;
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let index = i32::try_from(i).ok()?;
        // SAFETY: the pointer and length describe `name`; a null pointer with no room only asks for the length.
        let key_len = unsafe { raw::tree_map_key(handle, name.as_ptr(), name.len(), index, std::ptr::null_mut(), 0) };
        let Ok(key_len) = usize::try_from(key_len) else { break };
        let mut key = vec![0u8; key_len];
        // SAFETY: `key` has exactly the key's length in writable bytes.
        unsafe { raw::tree_map_key(handle, name.as_ptr(), name.len(), index, key.as_mut_ptr(), key.len()) };
        let mut slot = [0u8; 16];
        // SAFETY: the pointer and length describe `name`; `slot` is the 16 bytes the host writes.
        let found = unsafe { raw::tree_map_get(handle, name.as_ptr(), name.len(), index, slot.as_mut_ptr()) };
        if found == 0 {
            break;
        }
        let value = tree_slot(&slot, |bytes| {
            // SAFETY: the pointer and length describe `name`; `bytes` has room for the text's length the host gave.
            unsafe { raw::tree_map_text(handle, name.as_ptr(), name.len(), index, bytes.as_mut_ptr(), bytes.len()) };
        });
        entries.push((String::from_utf8_lossy(&key).into_owned(), value));
    }
    Some(entries)
}

/// Asks to keep `value` under `key` in the map tree value `name`.
pub(crate) fn tree_map_put(handle: i32, name: &str, key: &str, value: &EventSlot<'_>) -> bool {
    crate::batch::sync();
    #[cfg(target_arch = "wasm32")]
    {
        // In WebAssembly a text's place is its address in the script's memory.
        let Some(slot) = encode_event(std::slice::from_ref(value), |text| u32::try_from(text.as_ptr() as usize).ok()) else { return false };
        // SAFETY: the pointers and lengths describe `name`, `key` and the 16 bytes of `slot`, and a
        // text in it lives for this call; the host only reads.
        unsafe { raw::tree_map_put(handle, name.as_ptr(), name.len(), key.as_ptr(), key.len(), slot.as_ptr()) != 0 }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        raw::tree_map_put(handle, name.as_bytes(), key.as_bytes(), value) != 0
    }
}

pub(crate) fn tree_map_remove(handle: i32, name: &str, key: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointers and lengths describe `name` and `key`; the host only reads.
    unsafe { raw::tree_map_remove(handle, name.as_ptr(), name.len(), key.as_ptr(), key.len()) != 0 }
}

pub(crate) fn tree_map_clear(handle: i32, name: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::tree_map_clear(handle, name.as_ptr(), name.len()) != 0 }
}

/// Asks to change the list tree value `name`: `op` 0 adds `value` at the end, 1 inserts it at
/// `index`, 2 puts it in place of the item at `index`.
pub(crate) fn tree_list_put(handle: i32, name: &str, op: i32, index: i32, value: &EventSlot<'_>) -> bool {
    crate::batch::sync();
    #[cfg(target_arch = "wasm32")]
    {
        // In WebAssembly a text's place is its address in the script's memory.
        let Some(slot) = encode_event(std::slice::from_ref(value), |text| u32::try_from(text.as_ptr() as usize).ok()) else { return false };
        // SAFETY: the pointers and lengths describe `name` and the 16 bytes of `slot`, and a text
        // in it lives for this call; the host only reads.
        unsafe { raw::tree_list_put(handle, name.as_ptr(), name.len(), op, index, slot.as_ptr()) != 0 }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        raw::tree_list_put(handle, name.as_bytes(), op, index, value) != 0
    }
}

pub(crate) fn tree_list_remove(handle: i32, name: &str, index: i32) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::tree_list_remove(handle, name.as_ptr(), name.len(), index) != 0 }
}

pub(crate) fn tree_list_clear(handle: i32, name: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::tree_list_clear(handle, name.as_ptr(), name.len()) != 0 }
}

pub(crate) fn tree_finish(handle: i32, succeeded: bool) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::tree_finish(handle, i32::from(succeeded)) != 0 }
}

pub(crate) fn ui_set_text(handle: i32, element: &str, text: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointers and lengths describe `element` and `text`; the host only reads.
    unsafe { raw::ui_set_text(handle, element.as_ptr(), element.len(), text.as_ptr(), text.len()) != 0 }
}

pub(crate) fn ui_set_value(handle: i32, element: &str, value: f64) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `element`; the host only reads.
    unsafe { raw::ui_set_value(handle, element.as_ptr(), element.len(), value) != 0 }
}

pub(crate) fn ui_add(handle: i32, parent: &str, what: &str, name: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointers and lengths describe the three texts; the host only reads.
    unsafe { raw::ui_add(handle, parent.as_ptr(), parent.len(), what.as_ptr(), what.len(), name.as_ptr(), name.len()) != 0 }
}

pub(crate) fn ui_remove(handle: i32, name: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::ui_remove(handle, name.as_ptr(), name.len()) != 0 }
}

pub(crate) fn ui_value(handle: i32, element: &str) -> Option<f64> {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `element`; the host only reads.
    let value = unsafe { raw::ui_value(handle, element.as_ptr(), element.len()) };
    (!value.is_nan()).then_some(value)
}

pub(crate) fn ui_text(handle: i32, element: &str) -> Option<String> {
    crate::batch::sync();
    let mut room = vec![0u8; 256];
    // SAFETY: `room` has `room.len()` writable bytes; the name is read only.
    let full = unsafe { raw::ui_text(handle, element.as_ptr(), element.len(), room.as_mut_ptr(), room.len()) };
    let full = usize::try_from(full).ok()?;
    if full > room.len() {
        room = vec![0u8; full];
        // SAFETY: as above, with room for the whole text.
        unsafe { raw::ui_text(handle, element.as_ptr(), element.len(), room.as_mut_ptr(), room.len()) };
    }
    room.truncate(full);
    String::from_utf8(room).ok()
}

pub(crate) fn ui_set_style(handle: i32, element: &str, property: &str, value: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointers and lengths describe the three texts; the host only reads.
    unsafe { raw::ui_set_style(handle, element.as_ptr(), element.len(), property.as_ptr(), property.len(), value.as_ptr(), value.len()) != 0 }
}

pub(crate) fn ui_class(handle: i32, element: &str, class: &str, mode: i32) -> bool {
    crate::batch::sync();
    // SAFETY: the pointers and lengths describe `element` and `class`; the host only reads.
    unsafe { raw::ui_class(handle, element.as_ptr(), element.len(), class.as_ptr(), class.len(), mode) != 0 }
}

pub(crate) fn ui_focus(handle: i32, element: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `element`; the host only reads.
    unsafe { raw::ui_focus(handle, element.as_ptr(), element.len()) != 0 }
}

pub(crate) fn ui_show(handle: i32, element: &str, visible: bool) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `element`; the host only reads.
    unsafe { raw::ui_show(handle, element.as_ptr(), element.len(), i32::from(visible)) != 0 }
}

pub(crate) fn sound_play(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::sound_play(handle) != 0 }
}

pub(crate) fn sound_stop(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::sound_stop(handle) != 0 }
}

pub(crate) fn timeline_play(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::timeline_play(handle) != 0 }
}

pub(crate) fn timeline_stop(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::timeline_stop(handle) != 0 }
}

pub(crate) fn cutscene_play(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::cutscene_play(handle) != 0 }
}

pub(crate) fn cutscene_stop(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::cutscene_stop(handle) != 0 }
}

pub(crate) fn cutscene_pause(handle: i32, paused: bool) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::cutscene_pause(handle, i32::from(paused)) != 0 }
}

pub(crate) fn cutscene_seek(handle: i32, seconds: f32) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::cutscene_seek(handle, seconds) != 0 }
}

pub(crate) fn cutscene_playing(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::cutscene_playing(handle) != 0 }
}

pub(crate) fn sound_play_at(path: &str, position: [f32; 3], volume: f32) -> bool {
    crate::batch::sync();
    let [x, y, z] = position;
    // SAFETY: the pointer and length describe `path`; the host only reads.
    unsafe { raw::sound_play_at(path.as_ptr(), path.len(), x, y, z, volume) != 0 }
}

/// Longest sound group name the host reads, in bytes; no group has a longer one.
const MAX_GROUP_NAME_BYTES: usize = 128;

/// `None`, without asking the host, for a name no group has.
pub(crate) fn sound_group_volume(group: &str) -> Option<f32> {
    if group.len() > MAX_GROUP_NAME_BYTES {
        return None;
    }
    crate::batch::sync();
    // SAFETY: the pointer and length describe `group`; the host only reads.
    let volume = unsafe { raw::sound_group_volume(group.as_ptr(), group.len()) };
    (volume >= 0.0).then_some(volume)
}

/// False, without asking the host, for a name no group has or a volume that is not a number.
pub(crate) fn sound_group_set_volume(group: &str, volume: f32) -> bool {
    if group.len() > MAX_GROUP_NAME_BYTES || !volume.is_finite() {
        return false;
    }
    crate::batch::sync();
    // SAFETY: the pointer and length describe `group`; the host only reads.
    unsafe { raw::sound_group_set_volume(group.as_ptr(), group.len(), volume) != 0 }
}

pub(crate) fn scene_load(path: &str, additive: bool) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `path`; the host only reads.
    unsafe { raw::scene_load(path.as_ptr(), path.len(), i32::from(additive)) != 0 }
}

pub(crate) fn scene_unload(path: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `path`; the host only reads.
    unsafe { raw::scene_unload(path.as_ptr(), path.len()) != 0 }
}

/// Longest pack name the host reads, in bytes; no pack has a longer one.
const MAX_PACK_NAME_BYTES: usize = 256;

/// False, without asking the host, for a name no pack has.
pub(crate) fn pack_ask(name: &str, load: bool) -> bool {
    if name.len() > MAX_PACK_NAME_BYTES {
        return false;
    }
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { if load { raw::pack_load(name.as_ptr(), name.len()) != 0 } else { raw::pack_unload(name.as_ptr(), name.len()) != 0 } }
}

/// `None`, without asking the host, for a name no pack has.
pub(crate) fn pack_progress(name: &str) -> Option<f32> {
    if name.len() > MAX_PACK_NAME_BYTES {
        return None;
    }
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    let progress = unsafe { raw::pack_progress(name.as_ptr(), name.len()) };
    (progress >= 0.0).then_some(progress)
}

pub(crate) fn scene_load_progress() -> Option<f32> {
    crate::batch::sync();
    // SAFETY: the call takes nothing and returns a number.
    let progress = unsafe { raw::scene_load_progress() };
    (progress >= 0.0).then_some(progress)
}

/// Each scene of the packs installed after the game, with its pack.
pub(crate) fn added_scenes() -> Vec<[String; 2]> {
    crate::batch::sync();
    // SAFETY: an index below 0 asks only for the count; no room is given and none is written.
    let count = unsafe { raw::added_scene(-1, 0, std::ptr::null_mut(), 0) };
    (0..count.max(0))
        .filter_map(|index| {
            let field = |field: i32| {
                host_text(|out, cap| {
                    // SAFETY: `out` has `cap` writable bytes.
                    unsafe { raw::added_scene(index, field, out, cap) }
                })
            };
            Some([field(0)?, field(1)?])
        })
        .collect()
}

pub(crate) fn object_ref(handle: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::object_ref(handle) }
}

pub(crate) fn object_of(reference: i32) -> i32 {
    crate::batch::kept_object(reference, || {
        crate::batch::sync();
        // SAFETY: plain numbers in and out.
        unsafe { raw::object_of(reference) }
    })
}

pub(crate) fn name_of(handle: i32) -> String {
    crate::batch::sync();
    // SAFETY: a null pointer with no room only asks for the length.
    let len = unsafe { raw::name_of(handle, std::ptr::null_mut(), 0) };
    let mut bytes = vec![0u8; usize::try_from(len).unwrap_or(0)];
    // SAFETY: `bytes` has exactly `len` writable bytes, at most what the host writes.
    unsafe { raw::name_of(handle, bytes.as_mut_ptr(), bytes.len()) };
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn component_get(handle: i32, component: &str, field: &str) -> Option<[f32; 3]> {
    crate::batch::sync();
    let mut out = [0.0f32; 3];
    // SAFETY: the pointers and lengths describe `component` and `field`, which the host only reads;
    // `out` is 3 writable f32, exactly what the host writes.
    let found = unsafe { raw::component_get(handle, component.as_ptr(), component.len(), field.as_ptr(), field.len(), out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn component_set(handle: i32, component: &str, field: &str, value: [f32; 3]) -> bool {
    crate::batch::sync();
    // SAFETY: the pointers and lengths describe `component`, `field` and the 3 f32 of `value`; the
    // host only reads.
    unsafe { raw::component_set(handle, component.as_ptr(), component.len(), field.as_ptr(), field.len(), value.as_ptr()) != 0 }
}

pub(crate) fn lighting_get(field: &str) -> Option<[f32; 3]> {
    crate::batch::sync();
    let mut out = [0.0f32; 3];
    // SAFETY: the pointer and length describe `field`, which the host only reads; `out` is 3
    // writable f32, exactly what the host writes.
    let found = unsafe { raw::lighting_get(field.as_ptr(), field.len(), out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn lighting_set(field: &str, value: [f32; 3]) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `field` and the 3 f32 of `value`; the host only reads.
    unsafe { raw::lighting_set(field.as_ptr(), field.len(), value.as_ptr()) != 0 }
}

pub(crate) fn transform_get_of(handle: i32) -> [f32; 9] {
    crate::batch::other_transform(handle, || {
        crate::batch::sync();
        let mut values = [0.0f32; 9];
        // SAFETY: `values` is 9 writable f32, exactly what the host writes.
        unsafe { raw::transform_get_of(handle, values.as_mut_ptr()) }
        values
    })
}

pub(crate) fn parent_of(handle: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::parent_of(handle) }
}

pub(crate) fn child_count(handle: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::child_count(handle) }
}

pub(crate) fn child_of(handle: i32, index: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::child_of(handle, index) }
}

pub(crate) fn world_transform_of(handle: i32) -> Option<[f32; 9]> {
    crate::batch::sync();
    let mut out = [0.0f32; 9];
    // SAFETY: `out` is 9 writable f32, what the host writes.
    let found = unsafe { raw::world_transform_of(handle, out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn world_axes_of(handle: i32) -> Option<[f32; 9]> {
    crate::batch::sync();
    let mut out = [0.0f32; 9];
    // SAFETY: `out` is 9 writable f32, what the host writes.
    let found = unsafe { raw::world_axes_of(handle, out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn world_place_of(handle: i32, values: &[f32; 6]) -> bool {
    crate::batch::forget_others();
    crate::batch::sync();
    // SAFETY: `values` is 6 readable f32, exactly what the host reads.
    unsafe { raw::world_place_of(handle, values.as_ptr()) != 0 }
}

pub(crate) fn transform_set_of(handle: i32, values: &[f32; 9]) {
    crate::batch::forget_others();
    crate::batch::sync();
    // SAFETY: `values` is 9 readable f32, exactly what the host reads.
    unsafe { raw::transform_set_of(handle, values.as_ptr()) }
}

pub(crate) fn spawn(prefab: &str, position: [f32; 3]) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `prefab`; the host only reads.
    unsafe { raw::spawn(prefab.as_ptr(), prefab.len(), position[0], position[1], position[2]) != 0 }
}

pub(crate) fn destroy(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::destroy(handle) != 0 }
}

pub(crate) fn send(handle: i32, name: &str, value: f32) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::send(handle, name.as_ptr(), name.len(), value) != 0 }
}

/// The name of the message being delivered, or an empty string outside `bayleaf_message`.
pub(crate) fn message_name() -> String {
    crate::batch::sync();
    let mut buffer = [0u8; 64];
    // SAFETY: `buffer` is 64 writable bytes and the host writes at most `cap` of them.
    let len = unsafe { raw::message_name(buffer.as_mut_ptr(), buffer.len()) };
    let len = usize::try_from(len).unwrap_or(0).min(buffer.len());
    String::from_utf8_lossy(&buffer[..len]).into_owned()
}

pub(crate) fn pad_connected() -> bool {
    crate::batch::sync();
    // SAFETY: no arguments; the host returns a plain number.
    unsafe { raw::pad_connected() != 0 }
}

pub(crate) fn pad_axis(index: i32) -> f32 {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::pad_axis(index) }
}

pub(crate) fn pad_button(index: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::pad_button(index) != 0 }
}

pub(crate) fn pad_can_vibrate() -> bool {
    crate::batch::sync();
    // SAFETY: a plain number out.
    unsafe { raw::pad_can_vibrate() != 0 }
}

/// A shape kept for this frame (see [`crate::draw`]); numbers that are not finite are not sent
/// (the host stops a script that sends them).
pub(crate) fn draw(kind: i32, a: [f32; 3], b: [f32; 3], size: f32, color: [f32; 4]) -> bool {
    if !(a.iter().chain(&b).chain(&color).all(|v| v.is_finite()) && size.is_finite()) {
        return false;
    }
    crate::batch::sync();
    let ([ax, ay, az], [bx, by, bz], [red, green, blue, alpha]) = (a, b, color);
    #[cfg(target_arch = "wasm32")]
    // SAFETY: plain numbers in and out.
    let kept = unsafe { raw::draw(kind, ax, ay, az, bx, by, bz, size, red, green, blue, alpha) };
    #[cfg(not(target_arch = "wasm32"))]
    let kept = raw::draw(kind, [ax, ay, az, bx, by, bz, size, red, green, blue, alpha]);
    kept != 0
}

/// A text label kept for this frame; longer than 256 bytes, or numbers that are not finite, it is
/// not sent.
pub(crate) fn draw_text(text: &str, at: [f32; 3], color: [f32; 4]) -> bool {
    if text.len() > 256 || !at.iter().chain(&color).all(|v| v.is_finite()) {
        return false;
    }
    crate::batch::sync();
    let ([x, y, z], [red, green, blue, alpha]) = (at, color);
    #[cfg(target_arch = "wasm32")]
    // SAFETY: the pointer and length describe `text`; the host only reads.
    let kept = unsafe { raw::draw_text(text.as_ptr(), text.len(), x, y, z, red, green, blue, alpha) };
    #[cfg(not(target_arch = "wasm32"))]
    let kept = raw::draw_text(text, [x, y, z, red, green, blue, alpha]);
    kept != 0
}

/// 1 asked, 0 asked too often in this call, -1 no gamepad here that vibrates. Numbers that are
/// not finite are not sent (the host stops a script that sends them).
pub(crate) fn pad_vibrate(strong: f32, weak: f32, seconds: f32) -> i32 {
    if !(strong.is_finite() && weak.is_finite() && seconds.is_finite()) {
        return 0;
    }
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::pad_vibrate(strong, weak, seconds) }
}

pub(crate) fn touch_count() -> usize {
    crate::batch::sync();
    // SAFETY: a plain number out.
    usize::try_from(unsafe { raw::touch_count() }).unwrap_or(0)
}

/// The finger at `index`: its number and where it is; `None` past the last.
pub(crate) fn touch_point(index: usize) -> Option<(u32, [f32; 2])> {
    crate::batch::sync();
    let mut xy = [0.0f32; 2];
    // SAFETY: `xy` is 2 writable f32, exactly what the host writes.
    let id = unsafe { raw::touch_point(i32::try_from(index).unwrap_or(i32::MAX), xy.as_mut_ptr()) };
    u32::try_from(id).ok().filter(|id| *id > 0).map(|id| (id, xy))
}

pub(crate) fn gesture(kind: i32) -> f32 {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::gesture(kind) }
}

pub(crate) fn gesture_at() -> Option<[f32; 2]> {
    crate::batch::sync();
    let mut xy = [0.0f32; 2];
    // SAFETY: `xy` is 2 writable f32, exactly what the host writes.
    let found = unsafe { raw::gesture_at(xy.as_mut_ptr()) };
    (found != 0).then_some(xy)
}

/// Longest action name the host takes (`map/action`); longer ones are a fault there, so they are
/// not sent.
const MAX_ACTION_NAME: usize = 129;

pub(crate) fn binding_listen(action: &str, slot: usize) -> bool {
    let Ok(slot) = i32::try_from(slot) else { return false };
    if action.len() > MAX_ACTION_NAME {
        return false;
    }
    crate::batch::sync();
    // SAFETY: the pointer and length describe `action`, which the host only reads.
    unsafe { raw::binding_listen(action.as_ptr(), action.len(), slot) != 0 }
}

pub(crate) fn binding_cancel() -> bool {
    crate::batch::sync();
    // SAFETY: a plain number out.
    unsafe { raw::binding_cancel() != 0 }
}

pub(crate) fn binding_listening() -> bool {
    crate::batch::sync();
    // SAFETY: a plain number out.
    unsafe { raw::binding_listening() != 0 }
}

pub(crate) fn binding_reset(action: &str) -> bool {
    if action.len() > MAX_ACTION_NAME {
        return false;
    }
    crate::batch::sync();
    // SAFETY: the pointer and length describe `action`, which the host only reads.
    unsafe { raw::binding_reset(action.as_ptr(), action.len()) != 0 }
}

/// The action's bindings, as written or (`readable`) as players read them; `None` for an action
/// the project's Input Map does not have.
pub(crate) fn bindings(action: &str, readable: bool) -> Option<Vec<String>> {
    if action.len() > MAX_ACTION_NAME {
        return None;
    }
    crate::batch::sync();
    // SAFETY: an index below 0 asks only for the count; no room is given and none is written.
    let count = unsafe { raw::binding_get(action.as_ptr(), action.len(), -1, 0, std::ptr::null_mut(), 0) };
    let count = usize::try_from(count).ok()?;
    let mut out = Vec::with_capacity(count);
    for index in 0..i32::try_from(count).unwrap_or(0) {
        let text = host_text(|room, cap| {
            // SAFETY: the pointer and length describe `action`; `room` has `cap` writable bytes.
            unsafe { raw::binding_get(action.as_ptr(), action.len(), index, i32::from(readable), room, cap) }
        })?;
        out.push(text);
    }
    Some(out)
}

/// The actions of the same map that share a binding with `action`, as `map/action`.
pub(crate) fn binding_conflicts(action: &str) -> Vec<String> {
    if action.len() > MAX_ACTION_NAME {
        return Vec::new();
    }
    let text = host_text(|room, cap| {
        // SAFETY: the pointer and length describe `action`; `room` has `cap` writable bytes.
        unsafe { raw::binding_conflicts(action.as_ptr(), action.len(), room, cap) }
    });
    text.map(|t| t.split(", ").filter(|s| !s.is_empty()).map(str::to_owned).collect()).unwrap_or_default()
}

/// The handle of the first object a ray hits (0 for none), its distance and the hit point.
pub(crate) fn raycast(origin: [f32; 3], direction: [f32; 3], max: f32) -> (i32, [f32; 4]) {
    crate::batch::sync();
    let mut out = [0.0f32; 4];
    let [ox, oy, oz] = origin;
    let [dx, dy, dz] = direction;
    // SAFETY: `out` is 4 writable f32, exactly what the host writes.
    let handle = unsafe { raw::raycast(ox, oy, oz, dx, dy, dz, max, out.as_mut_ptr()) };
    (handle, out)
}

/// The handle of the first object a ball moving along a ray touches (0 for none), how far its
/// centre went and where it touched.
pub(crate) fn sweep(origin: [f32; 3], direction: [f32; 3], radius: f32, max: f32) -> (i32, [f32; 4]) {
    crate::batch::sync();
    let [ox, oy, oz] = origin;
    let [dx, dy, dz] = direction;
    let given = [ox, oy, oz, dx, dy, dz, radius, max];
    let mut out = [0.0f32; 4];
    // SAFETY: `given` is 8 readable f32 and `out` 4 writable ones, exactly what the host reads and writes.
    let handle = unsafe { raw::sweep(given.as_ptr(), out.as_mut_ptr()) };
    (handle, out)
}

/// Asks again with room for every item when the first room was too small: the items' bytes.
fn gathered(size: usize, mut ask: impl FnMut(*mut u8, i32) -> i32) -> Vec<u8> {
    let mut room = vec![0u8; 64 * size];
    let total = usize::try_from(ask(room.as_mut_ptr(), 64)).unwrap_or(0);
    if total > 64 {
        room = vec![0u8; total * size];
        let again = usize::try_from(ask(room.as_mut_ptr(), i32::try_from(total).unwrap_or(i32::MAX))).unwrap_or(0);
        room.truncate(again.min(total) * size);
    } else {
        room.truncate(total * size);
    }
    room
}

/// The handles of the colliders an area touches: `kind` 0 a ball (`size[0]` its radius), 1 a box
/// (`size` its whole size), 2 an upright capsule (`size[0]` its radius, `size[1]` its whole height).
pub(crate) fn overlap(kind: i32, centre: [f32; 3], size: [f32; 3], rotation: [f32; 3], layers: u32) -> Vec<i32> {
    crate::batch::sync();
    let given = [centre[0], centre[1], centre[2], size[0], size[1], size[2], rotation[0], rotation[1], rotation[2]];
    // SAFETY: `given` is 9 readable f32 and `out` has room for `cap` handles of 4 bytes.
    let bytes = gathered(4, |out, cap| unsafe { raw::overlap(kind, layers as i32, given.as_ptr(), out, cap) });
    bytes.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c)).collect()
}

/// Every collider a ray, or a ball along it, meets: the handle, the distance and the point of each,
/// nearest first.
pub(crate) fn raycast_all(origin: [f32; 3], direction: [f32; 3], radius: f32, max: f32, layers: u32) -> Vec<(i32, [f32; 4])> {
    crate::batch::sync();
    let given = [origin[0], origin[1], origin[2], direction[0], direction[1], direction[2], radius, max];
    // SAFETY: `given` is 8 readable f32 and `out` has room for `cap` hits of 20 bytes.
    let bytes = gathered(20, |out, cap| unsafe { raw::raycast_all(given.as_ptr(), layers as i32, out, cap) });
    let word = |c: &[u8], at: usize| [c[at], c[at + 1], c[at + 2], c[at + 3]];
    bytes.as_chunks::<20>().0.iter().map(|c| (i32::from_le_bytes(word(c, 0)), [4, 8, 12, 16].map(|at| f32::from_le_bytes(word(c, at))))).collect()
}

/// The layer of the object with `handle`.
pub(crate) fn layer_of(handle: i32) -> u32 {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    u32::try_from(unsafe { raw::layer_of(handle) }).unwrap_or(0)
}

/// Asks to put the object with `handle` on `layer` after the step.
pub(crate) fn layer_set(handle: i32, layer: u32) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::layer_set(handle, i32::try_from(layer).unwrap_or(-1)) != 0 }
}

/// Whether the object with `handle` is switched on itself (`own`), or on in the world: it and every
/// object above it switched on.
pub(crate) fn active_of(handle: i32, own: bool) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    (unsafe { if own { raw::active_of(handle) } else { raw::active_in_world(handle) } }) != 0
}

/// Asks to switch the object with `handle` on or off after the step.
pub(crate) fn active_set(handle: i32, on: bool) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::active_set(handle, i32::from(on)) != 0 }
}

pub(crate) fn sprite_image(handle: i32, image: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `image`; the host only reads.
    unsafe { raw::sprite_image(handle, image.as_ptr(), image.len()) != 0 }
}

/// The number of the layer named `name`.
pub(crate) fn layer_named(name: &str) -> Option<u32> {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`, which the host only reads.
    u32::try_from(unsafe { raw::layer_named(name.as_ptr(), name.len()) }).ok()
}

/// A text the host writes into room the guest gives: asked with no room first for its length.
fn host_text(mut call: impl FnMut(*mut u8, usize) -> i32) -> Option<String> {
    crate::batch::sync();
    let mut room = vec![0u8; 256];
    let full = usize::try_from(call(room.as_mut_ptr(), room.len())).ok()?;
    if full > room.len() {
        room = vec![0u8; full];
        call(room.as_mut_ptr(), room.len());
    }
    room.truncate(full);
    Some(String::from_utf8_lossy(&room).into_owned())
}

/// Longest game text key, in bytes; the host stops a script that asks for a longer one.
const MAX_TEXT_KEY: usize = 128;
/// Longest language code, in bytes; the host stops a script that gives a longer one.
const MAX_LANGUAGE_CODE: usize = 35;

/// `key`'s game text in the language the game plays in; a key no table can hold gives itself.
pub(crate) fn text_get(key: &str) -> String {
    if key.len() > MAX_TEXT_KEY {
        return key.to_owned();
    }
    host_text(|out, cap| {
        // SAFETY: the pointer and length describe `key`, which the host only reads; `out` has
        // `cap` writable bytes.
        unsafe { raw::text_get(key.as_ptr(), key.len(), out, cap) }
    })
    .unwrap_or_else(|| key.to_owned())
}

/// Counted text `key`'s form for `count` in the language the game plays in, `{count}` filled in; a
/// key no table can hold gives itself.
pub(crate) fn text_count(key: &str, count: i32) -> String {
    if key.len() > MAX_TEXT_KEY {
        return key.to_owned();
    }
    host_text(|out, cap| {
        // SAFETY: the pointer and length describe `key`, which the host only reads; `out` has
        // `cap` writable bytes.
        unsafe { raw::text_count(key.as_ptr(), key.len(), count, out, cap) }
    })
    .unwrap_or_else(|| key.to_owned())
}

/// The language the game plays in.
pub(crate) fn language_get() -> String {
    host_text(|out, cap| {
        // SAFETY: `out` has `cap` writable bytes.
        unsafe { raw::language_get(out, cap) }
    })
    .unwrap_or_default()
}

/// The project's languages, in order.
pub(crate) fn languages() -> Vec<String> {
    let mut out = Vec::new();
    for at in 0..i32::try_from(MAX_LANGUAGES).unwrap_or(0) {
        let language = host_text(|room, cap| {
            // SAFETY: `room` has `cap` writable bytes.
            unsafe { raw::language_at(at, room, cap) }
        });
        let Some(language) = language else { break };
        out.push(language);
    }
    out
}

/// Most languages a project has.
const MAX_LANGUAGES: usize = 64;

/// False, without asking the host, for a code no project offers.
pub(crate) fn language_set(code: &str) -> bool {
    if code.len() > MAX_LANGUAGE_CODE {
        return false;
    }
    crate::batch::sync();
    // SAFETY: the pointer and length describe `code`, which the host only reads.
    unsafe { raw::language_set(code.as_ptr(), code.len()) != 0 }
}

/// Longest slot name and label the host takes; longer ones are a fault there, so they are not sent.
const MAX_SLOT_NAME: usize = 64;
const MAX_SLOT_LABEL: usize = 256;

pub(crate) fn save_slot(name: &str, label: &str, picture: bool) -> bool {
    if name.len() > MAX_SLOT_NAME || label.len() > MAX_SLOT_LABEL {
        return false;
    }
    crate::batch::sync();
    // SAFETY: both pointers and lengths describe `name` and `label`, which the host only reads.
    unsafe { raw::save_slot(name.as_ptr(), name.len(), label.as_ptr(), label.len(), i32::from(picture)) != 0 }
}

/// Loads (`delete` false) or deletes a slot; false for a name no slot listed has.
pub(crate) fn slot_ask(name: &str, delete: bool) -> bool {
    if name.len() > MAX_SLOT_NAME {
        return false;
    }
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`, which the host only reads.
    let asked = unsafe { if delete { raw::delete_slot(name.as_ptr(), name.len()) } else { raw::load_slot(name.as_ptr(), name.len()) } };
    asked != 0
}

/// Each slot's name, label and time, newest first.
pub(crate) fn save_slots() -> Vec<[String; 3]> {
    crate::batch::sync();
    // SAFETY: an index below 0 asks only for the count; no room is given and none is written.
    let count = unsafe { raw::list_slots(-1, 0, std::ptr::null_mut(), 0) };
    (0..count.max(0))
        .filter_map(|index| {
            let field = |field: i32| {
                host_text(|out, cap| {
                    // SAFETY: `out` has `cap` writable bytes.
                    unsafe { raw::list_slots(index, field, out, cap) }
                })
            };
            Some([field(0)?, field(1)?, field(2)?])
        })
        .collect()
}

/// The name of `layer`, empty for one without a name.
pub(crate) fn layer_name(layer: u32) -> String {
    crate::batch::sync();
    let layer = i32::try_from(layer).unwrap_or(-1);
    // SAFETY: a null pointer with no room only asks for the length.
    let len = unsafe { raw::layer_name(layer, std::ptr::null_mut(), 0) };
    let mut bytes = vec![0u8; usize::try_from(len).unwrap_or(0)];
    // SAFETY: `bytes` has exactly `len` writable bytes, at most what the host writes.
    unsafe { raw::layer_name(layer, bytes.as_mut_ptr(), bytes.len()) };
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The bits of the layers named in `names`, separated by commas; every layer when it names none.
pub(crate) fn layer_mask(names: &str) -> u32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `names`, which the host only reads.
    unsafe { raw::layer_mask(names.as_ptr(), names.len()) as u32 }
}

pub(crate) fn apply_impulse(handle: i32, v: [f32; 3]) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::apply_impulse(handle, v[0], v[1], v[2]) != 0 }
}

pub(crate) fn set_velocity(handle: i32, v: [f32; 3]) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::set_velocity(handle, v[0], v[1], v[2]) != 0 }
}

pub(crate) fn velocity_of(handle: i32) -> Option<[f32; 3]> {
    crate::batch::sync();
    let mut out = [0.0f32; 3];
    // SAFETY: `out` is 3 writable f32, exactly what the host writes.
    let found = unsafe { raw::velocity_of(handle, out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

/// The Spline of the object `handle` at `distance` along it: point, direction and up (3 each),
/// then its length; `None` when it has none.
pub(crate) fn spline_sample(handle: i32, distance: f32) -> Option<[f32; 10]> {
    crate::batch::sync();
    let mut out = [0.0f32; 10];
    // SAFETY: `out` is 10 writable f32, exactly what the host writes.
    let found = unsafe { raw::spline_sample(handle, distance, out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn position_get_of(handle: i32) -> [f64; 3] {
    crate::batch::sync();
    let mut values = [0.0f64; 3];
    // SAFETY: `values` is 3 writable f64, exactly what the host writes.
    unsafe { raw::position_get_of(handle, values.as_mut_ptr()) }
    values
}

pub(crate) fn position_set_of(handle: i32, values: &[f64; 3]) {
    crate::batch::forget_others();
    crate::batch::sync();
    // SAFETY: `values` is 3 readable f64, exactly what the host reads.
    unsafe { raw::position_set_of(handle, values.as_ptr()) }
}

pub(crate) fn character_walk(handle: i32, v: [f32; 3]) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::character_walk(handle, v[0], v[1], v[2]) != 0 }
}

pub(crate) fn character_jump(handle: i32, speed: f32) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::character_jump(handle, speed) != 0 }
}

pub(crate) fn character_drop_through(handle: i32, seconds: f32) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::character_drop_through(handle, seconds) != 0 }
}

pub(crate) fn character_grounded(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::character_grounded(handle) != 0 }
}

pub(crate) fn character_velocity(handle: i32) -> Option<[f32; 3]> {
    crate::batch::sync();
    let mut out = [0.0f32; 3];
    // SAFETY: `out` is 3 writable f32, exactly what the host writes.
    let found = unsafe { raw::character_velocity(handle, out.as_mut_ptr()) };
    (found != 0).then_some(out)
}

pub(crate) fn character_set_velocity(handle: i32, v: [f32; 3], add: bool) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { if add { raw::character_push(handle, v[0], v[1], v[2]) != 0 } else { raw::character_set_velocity(handle, v[0], v[1], v[2]) != 0 } }
}

/// The corners of a path on the baked navigation from `from` to `to`; `None` when there is no way.
pub(crate) fn nav_path(from: [f32; 3], to: [f32; 3]) -> Option<Vec<[f32; 3]>> {
    crate::batch::sync();
    let given = [from[0], from[1], from[2], to[0], to[1], to[2]];
    let mut found = true;
    let bytes = gathered(12, |out, cap| {
        // SAFETY: `given` is 6 readable f32 and `out` has room for `cap` corners of 12 bytes.
        let total = unsafe { raw::nav_path(given.as_ptr(), out, cap) };
        found = total >= 0;
        total
    });
    let corner = |c: &[u8; 12]| [0, 4, 8].map(|i| f32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]));
    found.then(|| bytes.as_chunks::<12>().0.iter().map(corner).collect())
}

pub(crate) fn nav_move_to(handle: i32, to: [f32; 3]) -> bool {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    unsafe { raw::nav_move_to(handle, to[0], to[1], to[2]) != 0 }
}

pub(crate) fn nav_stop(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::nav_stop(handle) != 0 }
}

pub(crate) fn nav_status(handle: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::nav_status(handle) }
}

pub(crate) fn action(name: &str) -> f32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::action(name.as_ptr(), name.len()) }
}

pub(crate) fn action_state(name: &str) -> i32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::action_state(name.as_ptr(), name.len()) }
}

/// A value of the game's state (scope 0), a player's (scope 1; handle 0 for the first player) or a
/// saved one (scope 2).
pub(crate) fn state_get(scope: i32, handle: i32, name: &str) -> Option<f64> {
    crate::batch::sync();
    let mut out = 0.0f64;
    // SAFETY: the pointer and length describe `name`, which the host only reads; `out` is one
    // writable f64 that outlives the call.
    let set = unsafe { raw::state_get(scope, handle, name.as_ptr(), name.len(), &mut out) != 0 };
    set.then_some(out)
}

pub(crate) fn state_set(scope: i32, handle: i32, name: &str, value: f64) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::state_set(scope, handle, name.as_ptr(), name.len(), value) != 0 }
}

/// Makes a map active: the project's Input Map (handle 0) or an object's own.
pub(crate) fn input_map_set(handle: i32, map: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `map`; the host only reads.
    unsafe { raw::input_map_set(handle, map.as_ptr(), map.len()) != 0 }
}

pub(crate) fn game_end(won: bool) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::game_end(i32::from(won)) != 0 }
}

/// One value of an event as `event_send` lists it.
pub(crate) enum EventSlot<'a> {
    Number(f32),
    Whole(i32),
    Flag(bool),
    Vector([f32; 3]),
    Text(&'a str),
    Object(i32),
}

/// The list `event_send` reads: per value a kind and three words; `text_at` gives where each
/// text is in the memory the host reads.
fn encode_event(values: &[EventSlot<'_>], mut text_at: impl FnMut(&str) -> Option<u32>) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(values.len() * 16);
    for value in values {
        let words: [u32; 4] = match value {
            EventSlot::Number(v) => [0, v.to_bits(), 0, 0],
            EventSlot::Whole(v) => [1, *v as u32, 0, 0],
            EventSlot::Flag(v) => [2, u32::from(*v), 0, 0],
            EventSlot::Vector([x, y, z]) => [3, x.to_bits(), y.to_bits(), z.to_bits()],
            EventSlot::Text(text) => [4, text_at(text)?, u32::try_from(text.len()).ok()?, 0],
            EventSlot::Object(handle) => [5, *handle as u32, 0, 0],
        };
        words.iter().for_each(|w| out.extend_from_slice(&w.to_le_bytes()));
    }
    Some(out)
}

pub(crate) fn event_send(handle: i32, name: &str, values: &[EventSlot<'_>]) -> bool {
    crate::batch::sync();
    #[cfg(target_arch = "wasm32")]
    {
        // In WebAssembly a text's place is its address in the script's memory.
        let Some(listed) = encode_event(values, |text| u32::try_from(text.as_ptr() as usize).ok()) else { return false };
        // SAFETY: the pointers and lengths describe `name` and `listed`, and each text in the list
        // lives for this call; the host only reads.
        unsafe { raw::event_send(handle, name.as_ptr(), name.len(), listed.as_ptr(), values.len() as i32) != 0 }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        raw::event_send(handle, name.as_bytes(), values) != 0
    }
}

pub(crate) fn event_number(index: i32) -> f32 {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::event_number(index) }
}

pub(crate) fn event_whole(index: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::event_whole(index) }
}

pub(crate) fn event_flag(index: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::event_flag(index) != 0 }
}

pub(crate) fn event_vector(index: i32) -> [f32; 3] {
    crate::batch::sync();
    // SAFETY: plain numbers in and out.
    [0, 1, 2].map(|part| unsafe { raw::event_vector(index, part) })
}

pub(crate) fn event_object(index: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: a plain number in and out.
    unsafe { raw::event_object(index) }
}

pub(crate) fn event_text(index: i32) -> String {
    crate::batch::sync();
    // SAFETY: a null pointer with no room only asks for the length.
    let len = unsafe { raw::event_text(index, std::ptr::null_mut(), 0) };
    let mut bytes = vec![0u8; usize::try_from(len).unwrap_or(0)];
    // SAFETY: `bytes` has exactly `len` writable bytes, at most what the host writes.
    unsafe { raw::event_text(index, bytes.as_mut_ptr(), bytes.len()) };
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn script_component(handle: i32, name: &str) -> i32 {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::script_component(handle, name.as_ptr(), name.len()) }
}

pub(crate) fn component_is(handle: i32, script: i32, name: &str) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe { raw::component_is(handle, script, name.as_ptr(), name.len()) == 1 }
}

pub(crate) fn picture_refresh(handle: i32) -> bool {
    crate::batch::sync();
    // SAFETY: a number in, a number out.
    unsafe { raw::picture_refresh(handle) == 1 }
}

pub(crate) fn component_count(handle: i32) -> i32 {
    crate::batch::sync();
    // SAFETY: a number in, a number out.
    unsafe { raw::component_count(handle) }
}

pub(crate) fn self_component() -> i32 {
    crate::batch::sync();
    // SAFETY: no arguments; a plain number out.
    unsafe { raw::self_component() }
}

pub(crate) fn event_send_to(handle: i32, script: i32, name: &str, values: &[EventSlot<'_>]) -> bool {
    crate::batch::sync();
    #[cfg(target_arch = "wasm32")]
    {
        let Some(listed) = encode_event(values, |text| u32::try_from(text.as_ptr() as usize).ok()) else { return false };
        // SAFETY: the pointers and lengths describe `name` and `listed`, and each text in the list
        // lives for this call; the host only reads.
        unsafe { raw::event_send_to(handle, script, name.as_ptr(), name.len(), listed.as_ptr(), values.len() as i32) != 0 }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        raw::event_send_to(handle, Some(script), name.as_bytes(), values) != 0
    }
}

/// An output `call_function` wrote: its value, a text read with `call_text`.
pub(crate) enum CallSlot {
    Number(f32),
    Whole(i32),
    Flag(bool),
    Vector([f32; 3]),
    Text(String),
    Object(i32),
}

/// Asks for each output as the function gives it.
const AS_GIVEN: u32 = u32::MAX;

/// Runs function `name` of the component's script now, with `values`: the host's answer and the
/// outputs it gave, in order.
pub(crate) fn call_function(handle: i32, script: i32, name: &str, values: &[EventSlot<'_>]) -> (i32, Vec<CallSlot>) {
    crate::batch::sync();
    const PLACES: usize = 16;
    let mut prefilled = vec![0u8; PLACES * 16];
    for place in prefilled.as_chunks_mut::<16>().0 {
        place[..4].copy_from_slice(&AS_GIVEN.to_le_bytes());
    }
    #[cfg(target_arch = "wasm32")]
    let answer = {
        let Some(listed) = encode_event(values, |text| u32::try_from(text.as_ptr() as usize).ok()) else { return (0, Vec::new()) };
        // SAFETY: the pointers and lengths describe `name`, `listed` and `prefilled`, and each text
        // in the list lives for this call; the host reads them and writes only `prefilled`'s bytes.
        unsafe { raw::call_function(handle, script, name.as_ptr(), name.len(), listed.as_ptr(), values.len() as i32, prefilled.as_mut_ptr(), PLACES as i32) }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let answer = {
        let (answer, written) = raw::call_function(handle, script, name.as_bytes(), values, &prefilled);
        if written.len() == prefilled.len() {
            prefilled = written;
        }
        answer
    };
    let mut out = Vec::new();
    for (index, place) in prefilled.as_chunks::<16>().0.iter().enumerate() {
        let word = |i: usize| u32::from_le_bytes([place[i * 4], place[i * 4 + 1], place[i * 4 + 2], place[i * 4 + 3]]);
        let number = |i: usize| f32::from_bits(word(i));
        out.push(match word(0) {
            0 => CallSlot::Number(number(1)),
            1 => CallSlot::Whole(word(1) as i32),
            2 => CallSlot::Flag(word(1) != 0),
            3 => CallSlot::Vector([number(1), number(2), number(3)]),
            4 => {
                let mut bytes = vec![0u8; word(1) as usize];
                // SAFETY: `bytes` has exactly the text's length in writable bytes.
                unsafe { raw::call_text(index as i32, bytes.as_mut_ptr(), bytes.len()) };
                CallSlot::Text(String::from_utf8_lossy(&bytes).into_owned())
            }
            5 => CallSlot::Object(word(1) as i32),
            _ => break,
        });
    }
    (answer, out)
}

/// Gives back what the function this script answers gives (see [`crate::Script::call`]).
pub(crate) fn call_return(values: &[EventSlot<'_>]) -> bool {
    crate::batch::sync();
    #[cfg(target_arch = "wasm32")]
    {
        let Some(listed) = encode_event(values, |text| u32::try_from(text.as_ptr() as usize).ok()) else { return false };
        // SAFETY: the pointer describes `listed`, and each text in it lives for this call; the host
        // only reads.
        unsafe { raw::call_return(listed.as_ptr(), values.len() as i32) != 0 }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        raw::call_return(values) != 0
    }
}

pub(crate) fn event_subscribe(handle: i32, script: i32, name: &str, add: bool) -> bool {
    crate::batch::sync();
    // SAFETY: the pointer and length describe `name`; the host only reads.
    unsafe {
        if add {
            raw::event_subscribe(handle, script, name.as_ptr(), name.len()) != 0
        } else {
            raw::event_unsubscribe(handle, script, name.as_ptr(), name.len()) != 0
        }
    }
}

pub(crate) fn event_source() -> i32 {
    crate::batch::sync();
    // SAFETY: no arguments; a plain number out.
    unsafe { raw::event_source() }
}

pub(crate) fn event_source_component() -> i32 {
    crate::batch::sync();
    // SAFETY: no arguments; a plain number out.
    unsafe { raw::event_source_component() }
}

/// Makes `slot` the object the next calls are about, in a module that runs many objects: 0 when it
/// does not run, 1 when it does, 2 when its properties changed since last asked. A native script
/// asks it of its own object, slot 0.
pub(crate) fn slot_select(slot: i32) -> i32 {
    // SAFETY: a plain number in and out.
    unsafe { raw::slot_select(slot) }
}

/// Writes every object's frame entry of a module that runs many objects at `buffer` when it has room
/// for all; how many objects there are.
#[cfg(target_arch = "wasm32")]
pub(crate) fn frame_get(buffer: &mut [crate::Entry]) -> i32 {
    let room = i32::try_from(buffer.len()).unwrap_or(0);
    // SAFETY: the host writes at most `room` entries of 64 bytes, which `buffer` holds; an entry is
    // 64 bytes laid out as the host writes them (`repr(C)`, checked at compile time), and any bytes
    // are valid numbers.
    unsafe { raw::frame_get(buffer.as_mut_ptr().cast::<u8>(), room) }
}

/// A number that stays the same while handles name the same objects (the world's structure).
#[cfg(target_arch = "wasm32")]
pub(crate) fn world_stamp() -> i64 {
    // SAFETY: no arguments; a plain number out.
    unsafe { raw::world_stamp() }
}

/// Hands the frame back: the host applies the transforms marked changed.
#[cfg(target_arch = "wasm32")]
pub(crate) fn frame_set(buffer: &[crate::Entry]) {
    let count = i32::try_from(buffer.len()).unwrap_or(0);
    // SAFETY: the host reads `count` entries of 64 bytes, which `buffer` holds.
    unsafe { raw::frame_set(buffer.as_ptr().cast::<u8>(), count) }
}

/// Three numbers of a data field (`data_get`, `data_item`, `data_entry`), when there are some.
fn data_numbers(call: impl FnOnce(*mut f32) -> i32) -> Option<[f32; 3]> {
    crate::batch::sync();
    let mut out = [0.0f32; 3];
    (call(out.as_mut_ptr()) != 0).then_some(out)
}

/// A text of a data field (`data_text`, `data_item_text`, `data_key`, `data_entry_text`): asked for
/// its length first, then copied. `None` when there is no such text.
fn data_text(call: impl Fn(*mut u8, usize) -> i32) -> Option<String> {
    crate::batch::sync();
    let len = usize::try_from(call(std::ptr::null_mut(), 0)).ok()?;
    let mut bytes = vec![0u8; len];
    call(bytes.as_mut_ptr(), bytes.len());
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn data_get(file: &str, field: &str) -> Option<[f32; 3]> {
    // SAFETY: the pointers and lengths describe `file` and `field`, which the host only reads; `out`
    // is 3 writable f32, exactly what the host writes.
    data_numbers(|out| unsafe { raw::data_get(file.as_ptr(), file.len(), field.as_ptr(), field.len(), out) })
}

pub(crate) fn data_text_of(file: &str, field: &str) -> Option<String> {
    // SAFETY: the texts are read only; the room is `cap` writable bytes at `out` (none with a null pointer and 0).
    data_text(|out, cap| unsafe { raw::data_text(file.as_ptr(), file.len(), field.as_ptr(), field.len(), out, cap) })
}

pub(crate) fn data_len(file: &str, field: &str) -> Option<usize> {
    crate::batch::sync();
    // SAFETY: the pointers and lengths describe `file` and `field`; the host only reads.
    usize::try_from(unsafe { raw::data_len(file.as_ptr(), file.len(), field.as_ptr(), field.len()) }).ok()
}

pub(crate) fn data_item(file: &str, field: &str, index: usize) -> Option<[f32; 3]> {
    let index = i32::try_from(index).ok()?;
    // SAFETY: as `data_get`.
    data_numbers(|out| unsafe { raw::data_item(file.as_ptr(), file.len(), field.as_ptr(), field.len(), index, out) })
}

pub(crate) fn data_item_text(file: &str, field: &str, index: usize) -> Option<String> {
    let index = i32::try_from(index).ok()?;
    // SAFETY: as `data_text_of`.
    data_text(|out, cap| unsafe { raw::data_item_text(file.as_ptr(), file.len(), field.as_ptr(), field.len(), index, out, cap) })
}

pub(crate) fn data_key(file: &str, field: &str, index: usize) -> Option<String> {
    let index = i32::try_from(index).ok()?;
    // SAFETY: as `data_text_of`.
    data_text(|out, cap| unsafe { raw::data_key(file.as_ptr(), file.len(), field.as_ptr(), field.len(), index, out, cap) })
}

pub(crate) fn data_entry(file: &str, field: &str, key: &str) -> Option<[f32; 3]> {
    // SAFETY: as `data_get`, with `key` read only too.
    data_numbers(|out| unsafe { raw::data_entry(file.as_ptr(), file.len(), field.as_ptr(), field.len(), key.as_ptr(), key.len(), out) })
}

pub(crate) fn data_entry_text(file: &str, field: &str, key: &str) -> Option<String> {
    // SAFETY: as `data_text_of`, with `key` read only too.
    let texts = [(file.as_ptr(), file.len()), (field.as_ptr(), field.len()), (key.as_ptr(), key.len())];
    data_text(|out, cap| unsafe { raw::data_entry_text_of(texts, out, cap) })
}
