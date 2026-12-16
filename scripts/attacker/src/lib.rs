//! Hurts the object in `target` by `damage` each time F is pressed, through its Health script
//! (see `health`), and says what health it has left: the call gives it back at once.
//! Properties: `target`, an object; `damage` (default 1).

use bayleaf_script_sdk::{EventValue, Property, Script, key_down, log, property, property_object, script};

#[derive(Default)]
struct Attacker {
    held: bool,
}

impl Script for Attacker {
    const PROPERTIES: &'static [Property] = &[Property::Object("target"), Property::Number("damage", 1.0)];
    // It calls another script's function, so it runs alone when a step runs on several threads
    // (WebAssembly scripts that call do so anyway; built natively, a script says so here).
    const ALONE: bool = true;

    fn update(&mut self, _dt: f32) {
        let pressed = key_down("F") && !self.held;
        self.held = key_down("F");
        if !pressed {
            return;
        }
        let Some(health) = property_object("target").and_then(|target| target.component("Health")) else {
            log("no target with Health");
            return;
        };
        let damage = property("damage").unwrap_or(1.0);
        match health.call("hurt", &[EventValue::Number(damage)]) {
            Ok(outputs) => log(&format!("hit for {damage}: {} left", outputs.number(0))),
            Err(error) => log(&format!("could not hurt it: {error:?}")),
        }
    }
}

script!(Attacker);
