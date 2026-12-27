//! Domain model layer (no GTK widget ownership except thumbnail/preview codecs).
//!
//! - Storage & queries: `db` (`edit`, `filter`, `samples`, `tag_query`), `query` (`chips`, `tokens`), `history`, `drafts`
//! - Tags & operations: `tags` (`defs`, `focus`), `decal`, `dir_drop`, `drop_plan`, `rank_adjust`, `new_item`
//! - Workspace & prefs: `favorites`, `pane_layout`, `side_mode`, `stage`, `dnd`, `ui_prefs`, `view_prefs`
//! - Media & presentation: `identicon`, `open_apps`, `preview`, `templates`, `thumbnail`

pub mod db;
pub mod decal;
pub mod dir_drop;
pub mod dnd;
pub mod drafts;
pub mod drop_plan;
pub mod favorites;
pub mod history;
pub mod identicon;
pub mod new_item;
pub mod open_apps;
pub mod pane_layout;
pub mod preview;
pub mod query;
pub mod rank_adjust;
pub mod side_mode;
pub mod stage;
pub mod tags;
pub mod templates;
#[cfg(test)]
mod tests;
pub mod thumbnail;
pub mod ui_prefs;
pub mod view_prefs;
