//! The names of the enums (`.benum`) properties and data fields take their choices from
//! (`choicesFrom`), and whether they are flags, read for the Inspector and kept until the file
//! changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bayleaf_core::files::Stamp;

use bayleaf_engine::scene::enums::EnumList;
use bayleaf_engine::scene::inspector::InspectorItem;

type Read = Result<EnumList, String>;

#[derive(Default)]
pub(crate) struct EnumChoices {
    cache: HashMap<PathBuf, (Stamp, Read)>,
}

impl EnumChoices {
    /// The enum at `path` (relative to the project folder `base`): its names and whether they are
    /// flags, read again when the file changed; or why it cannot be read.
    pub(crate) fn list(&mut self, base: &Path, path: &str) -> Read {
        let file = base.join(path);
        if let Some((stamp, read)) = self.cache.get(&file)
            && stamp.unchanged(&file)
        {
            return read.clone();
        }
        let stamp = Stamp::of(&file);
        let read = EnumList::load(&file).map_err(|e| e.to_string());
        self.cache.insert(file, (stamp, read.clone()));
        read
    }

    /// Gives every property of `items` (groups' included) that names an enum its names as choices,
    /// and says whether they are flags; one whose enum cannot be read keeps none, so it shows as a
    /// plain field.
    pub(crate) fn fill(&mut self, base: &Path, items: &mut [InspectorItem]) {
        for item in items {
            match item {
                InspectorItem::Property(layout) => {
                    if let Some(path) = &layout.choices_from {
                        let list = self.list(base, path).unwrap_or_default();
                        (layout.choices, layout.flags) = (list.values, list.flags);
                    }
                }
                InspectorItem::Group { items, .. } => self.fill(base, items),
                InspectorItem::Button { .. } | InspectorItem::Note { .. } => {}
            }
        }
    }
}
