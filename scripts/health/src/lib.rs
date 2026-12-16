//! Keeps the object's health and lets other scripts hurt it: `hurt(amount)` takes `amount` away
//! and gives back what is left, at once, to the script that called it (see `attacker`).
//! Property: `health` to start with (default 10).

use bayleaf_script_sdk::{CallValue, Function, Property, Script, ValueKind, event, log, property, script};

#[derive(Default)]
struct Health {
    left: f32,
}

impl Script for Health {
    const PROPERTIES: &'static [Property] = &[Property::Number("health", 10.0)];
    const FUNCTIONS: &'static [Function] =
        &[Function { name: "hurt", inputs: &[("amount", ValueKind::Number)], outputs: &[("left", ValueKind::Number)], invoke: true, tree: false }];

    fn start(&mut self) {
        self.left = property("health").unwrap_or(10.0);
    }

    fn call(&mut self, name: &str) -> Option<Vec<CallValue>> {
        if name != "hurt" {
            return None;
        }
        self.left = (self.left - event::number(0)).max(0.0);
        if self.left == 0.0 {
            log("down");
        }
        Some(vec![CallValue::Number(self.left)])
    }
}

script!(Health);
