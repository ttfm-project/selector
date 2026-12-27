//! Pure domain core and read-only storage seams.
//!
//! No GTK widget or display dependencies belong under `domain`.

pub mod db;
pub mod dnd;
pub mod identicon;
pub mod prefs;
pub mod rank_adjust;
pub mod selection;
pub mod tags;

use ttfm::{TagType, TypedTag};

use self::db::{Page, TagCursor, TagFilter, TypeEntry};

/// Read-only autocomplete seam exposed to query-bar and tag-editor UI.
pub trait QueryCompleter {
    fn panel_candidates(&self, query: &str) -> Vec<String>;
    fn operand_candidates(&self, query: &str) -> Vec<String>;
}

/// Read-only tag/type catalog seam exposed to library, card, and menu UI.
pub trait TagCatalog {
    fn all_type_names(&self) -> Vec<String>;
    fn tag_rank(&self, tag: &TypedTag) -> Option<i64>;
    fn type_rank(&self, kind: &TagType) -> i64;
    fn knows_tag(&self, tag: &TypedTag) -> bool;
    fn knows_type(&self, kind: &TagType) -> bool;
    fn all_type_entry_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypeEntry>;
    fn all_tag_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag>;
    fn tags_for_type_page_with_seed(
        &self,
        tag_type: &TagType,
        filter: &TagFilter,
        offset: usize,
        limit: usize,
        random_seed: Option<u64>,
    ) -> Page<TypedTag>;
}
