//! The licences the Craft apps may use, from craft-contrib `standards/licences.md`, and the check of
//! a licence expression against them. `cargo xtask licences` checks the engine's dependencies with
//! it, and the engine checks a plugin's and its dependencies' licences when a project turns it on.

/// The licences allowed by craft-contrib `standards/licences.md`. MPL-2.0 is allowed only for
/// third-party code used unmodified, which is the only way dependencies are used here.
pub const ALLOWED: &[&str] = &[
    "ISC",
    "MIT",
    "MIT-0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "Unicode-3.0",
    "Zlib",
    "BSL-1.0",
    "0BSD",
    "Unlicense",
    "IJG",
    "NCSA",
    "CDLA-Permissive-2.0",
    "CC0-1.0",
    "CC-BY-4.0",
    "CC-BY-SA-4.0",
    "OFL-1.1",
    "Ubuntu-font-1.0",
    "Bitstream-Vera",
    "LicenseRef-Public-Domain",
    "MPL-2.0",
];

/// Crates offered under a choice of licences where one choice is not on the list, used under the one
/// that is: (crate, the licence it declares, the licence we use it under), as the other Craft apps do
/// (craft-anything, anicraft). A crate that declares another licence later needs a new decision.
pub const ELECTED: &[(&str, &str, &str)] = &[("self_cell", "Apache-2.0 OR GPL-2.0-only", "Apache-2.0")];

/// The identifiers in a licence expression. An expression is allowed when every one is.
pub fn identifiers(expression: &str) -> Vec<String> {
    let spaced = expression.replace(['(', ')'], " ");
    let mut out = Vec::new();
    // Old-style "MIT/Apache-2.0" means the same as "MIT OR Apache-2.0".
    for part in spaced.split(" OR ").flat_map(|p| p.split(" AND ")).flat_map(|p| p.split('/')) {
        let id = part.split_whitespace().collect::<Vec<_>>().join(" ");
        let id = id.strip_suffix('+').map(str::to_owned).unwrap_or(id);
        if !id.is_empty() {
            out.push(id);
        }
    }
    out
}

pub fn allowed(expression: &str) -> bool {
    let ids = identifiers(expression);
    !ids.is_empty() && ids.iter().all(|id| ALLOWED.contains(&id.as_str()))
}

/// The licence a crate is used under when it is in [`ELECTED`] with the licence it declares: one of
/// its choices, and allowed.
pub fn elected(name: &str, expression: &str) -> Option<&'static str> {
    ELECTED
        .iter()
        .find(|(crate_name, declared, _)| *crate_name == name && *declared == expression)
        .map(|(_, _, chosen)| *chosen)
        .filter(|chosen| allowed(chosen) && expression.split(" OR ").any(|choice| choice.trim() == *chosen))
}

/// Whether the crate `name` may be used under the licence expression it declares: allowed as
/// declared, or by a recorded choice ([`ELECTED`]).
pub fn passes(name: &str, expression: &str) -> bool {
    allowed(expression) || elected(name, expression).is_some()
}

#[cfg(test)]
mod tests {
    use super::{allowed, elected, identifiers};

    #[test]
    fn expressions_are_allowed_only_when_every_identifier_is() {
        assert!(allowed("MIT OR Apache-2.0"));
        assert!(allowed("(MIT OR Apache-2.0) AND Unicode-3.0"));
        assert!(allowed("Apache-2.0 WITH LLVM-exception"));
        assert!(allowed("MIT/Apache-2.0"));
        assert!(!allowed("MIT OR GPL-3.0"), "every identifier must be on the list, even in an OR");
        assert!(!allowed("LGPL-2.1"));
        assert!(!allowed(""));
        assert_eq!(identifiers("MPL-2.0+"), ["MPL-2.0"]);
    }

    #[test]
    fn a_recorded_choice_passes_only_for_its_crate_and_the_licence_it_declared() {
        assert_eq!(elected("self_cell", "Apache-2.0 OR GPL-2.0-only"), Some("Apache-2.0"));
        assert_eq!(elected("other", "Apache-2.0 OR GPL-2.0-only"), None, "the choice is per crate");
        assert_eq!(elected("self_cell", "GPL-2.0-only"), None, "a changed licence needs a new decision");
    }
}
