//! The names of the enums (`.benum`) properties and data fields take their choices from
//! (`choicesFrom`), read for the Inspector and kept until the file changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bayleaf_engine::scene::enums::EnumList;
use bayleaf_engine::scene::inspector::InspectorItem;

type Read = Result<Vec<String>, String>;

#[derive(Default)]
pub(crate) struct EnumChoices {
    cache: HashMap<PathBuf, (Option<SystemTime>, Read)>,
}

impl EnumChoices {
    /// The names of the enum at `path` (relative to the project folder `base`), read again when the
    /// file changed; or why they cannot be read.
    pub(crate) fn names(&mut self, base: &Path, path: &str) -> Read {
        let file = base.join(path);
        let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        if let Some((seen, read)) = self.cache.get(&file)
            && *seen == modified
        {
            return read.clone();
        }
        let read = EnumList::load(&file).map(|list| list.values).map_err(|e| e.to_string());
        self.cache.insert(file, (modified, read.clone()));
        read
    }

    /// Gives every property of `items` (groups' included) that names an enum its names as choices;
    /// one whose enum cannot be read keeps none, so it shows as a plain field.
    pub(crate) fn fill(&mut self, base: &Path, items: &mut [InspectorItem]) {
        for item in items {
            match item {
                InspectorItem::Property(layout) => {
                    if let Some(path) = &layout.choices_from {
                        layout.choices = self.names(base, path).unwrap_or_default();
                    }
                }
                InspectorItem::Group { items, .. } => self.fill(base, items),
                InspectorItem::Button { .. } | InspectorItem::Note { .. } => {}
            }
        }
    }
}
