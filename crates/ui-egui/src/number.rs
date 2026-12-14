//! Number fields that keep their keyboard. egui steps a number field by its drag speed on the Up
//! and Down keys and on a screen reader's Increment and Decrement, then rounds to the decimals it
//! shows; a whole-number field drags at a quarter unit a point, so those steps round back to where
//! they were and the field cannot be changed without a mouse. These fields take the steps first
//! and move by a whole step, and leave dragging as egui does it.

use egui::emath::Numeric;

/// A field over a whole number (`field` sets its range, speed, prefix and the like), whose keys and
/// a screen reader's Increment and Decrement step it by 1.
pub(crate) fn whole<'a, T: Numeric>(value: &'a mut T, field: impl FnOnce(egui::DragValue<'a>) -> egui::DragValue<'a> + 'a) -> impl egui::Widget + 'a {
    stepped(value, 1.0, field)
}

/// A field over `value` that the keys and a screen reader step by `step`; for a number shown
/// whole, or in steps larger than the field drags by.
pub(crate) fn stepped<'a, T: Numeric>(
    value: &'a mut T,
    step: f64,
    field: impl FnOnce(egui::DragValue<'a>) -> egui::DragValue<'a> + 'a,
) -> impl egui::Widget + 'a {
    move |ui: &mut egui::Ui| {
        // The field takes the next id, in the Ui it is added to.
        let steps = take_steps(ui, ui.next_auto_id());
        if steps != 0.0 {
            *value = T::from_f64(value.to_f64() + step * steps);
        }
        let mut response = ui.add(field(egui::DragValue::new(value)));
        // The field saw the stepped value as where it started: it changed all the same.
        if steps != 0.0 {
            response.mark_changed();
        }
        response
    }
}

/// How many steps up (less those down) the keys and a screen reader ask of the field `id` this
/// frame; taken, so the field does not step again by its drag speed.
fn take_steps(ui: &egui::Ui, id: egui::Id) -> f64 {
    let typing = ui.is_enabled() && ui.memory(|m| m.has_focus(id));
    let target = id.accesskit_id();
    ui.input_mut(|input| {
        let mut steps = 0.0;
        if typing {
            steps += input.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) as f64;
            steps -= input.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) as f64;
        }
        input.events.retain(|event| {
            let egui::Event::AccessKitActionRequest(request) = event else { return true };
            if request.target_node != target {
                return true;
            }
            match request.action {
                egui::accesskit::Action::Increment => steps += 1.0,
                egui::accesskit::Action::Decrement => steps -= 1.0,
                _ => return true,
            }
            false
        });
        steps
    })
}
