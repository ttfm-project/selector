//! Path card modal for moving, copying, renaming, and relocating files.

mod card;
mod env;
mod exec;
mod path_parts;
mod preflight;
mod widgets;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, TagType, TypedTag};

use crate::domain::tags::{is_dir, item_title, tag_value};
use crate::operations::dir_drop::item_copy_filename;

pub use self::card::{build_path_card_form, PathCardForm};
#[cfg(test)]
pub(crate) use self::env::MockPathEnv;
pub use self::env::{PathEnv, RealPathEnv};
pub use self::exec::execute_path_card_plan;
pub use self::widgets::build_path_card_preview;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Move,
    Copy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitialFocus {
    FullPath,
    Dir,
    Stem,
    Ext,
    Confirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialSep {
    None,
    Underscore,
    Hyphen,
}

impl SerialSep {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Underscore => "_",
            Self::Hyphen => "-",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "01",
            Self::Underscore => "_01",
            Self::Hyphen => "-01",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathConflictChoice {
    Rename,
    Overwrite,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathReplacedChoice {
    Refresh,
    Ignore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathSourceItem {
    pub item_id: ItemId,
    pub from_path: String,
    pub is_itemfile: bool,
    pub is_hardlink_entry: bool,
    pub is_dir: bool,
    pub is_abstract_item: bool,
    pub display_name: Option<String>,
    pub default_filename: Option<String>,
    pub default_to_path: Option<String>,
}

#[derive(Clone)]
pub struct PathCardRequest {
    pub op: OpKind,
    pub show_back: bool,
    pub initial_focus: InitialFocus,
    pub sources: Vec<PathSourceItem>,
    pub dest_dir: Option<PathBuf>,
    pub relocate_tags: Vec<TypedTag>,
    pub skipped_non_file: usize,
    pub env: Rc<dyn PathEnv>,
    pub on_refresh: Option<Rc<dyn Fn(&[PathBuf]) -> Result<(), String>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedPathOp {
    pub item_id: ItemId,
    pub from: PathBuf,
    pub to: PathBuf,
    pub is_itemfile: bool,
    pub is_hardlink_entry: bool,
    pub is_abstract_item: bool,
    pub skip: bool,
    pub overwrite: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathCardPlan {
    pub op: OpKind,
    pub inherit_tags: bool,
    pub allow_mkdir: bool,
    pub allow_add_index: bool,
    pub refresh_replaced_paths: Vec<PathBuf>,
    pub items: Vec<PlannedPathOp>,
}

fn valid_item_filename(item: &Item) -> Option<String> {
    let name = tag_value(item, SType::Name)?;
    let valid = !name.is_empty()
        && name != "."
        && name != ".."
        && Path::new(&name).file_name() == Some(std::ffi::OsStr::new(&name));
    valid.then_some(name)
}

pub fn source_items_from_items(
    items: &[Item],
    dest_dir: Option<&Path>,
) -> Vec<PathSourceItem> {
    let mut out = Vec::new();
    let path_type = TagType::Base(SType::Path);
    for item in items {
        if item.item_kind == ItemKind::Item {
            let display_name = item_title(item);
            let default_filename = valid_item_filename(item);
            let default_to_path = dest_dir
                .zip(default_filename.as_ref())
                .map(|(d, f)| d.join(f).to_string_lossy().to_string());
            out.push(PathSourceItem {
                item_id: item.id,
                from_path: String::new(),
                is_itemfile: false,
                is_hardlink_entry: false,
                is_dir: false,
                is_abstract_item: true,
                display_name: Some(display_name),
                default_filename,
                default_to_path,
            });
            continue;
        }
        if item.item_kind != ItemKind::File {
            continue;
        }
        let mut paths: Vec<String> = Vec::new();
        for entry in &item.tags.entries {
            if entry.typed_tag.tag_type() != path_type {
                continue;
            }
            let raw = entry.typed_tag.label.as_str();
            if !raw.is_empty() && !paths.contains(&raw) {
                paths.push(raw);
            }
        }
        if !paths.is_empty() {
            let is_hardlink_entry = paths.len() > 1;
            let item_is_dir = is_dir(item);
            for from_path in paths {
                let default_to_path = dest_dir.and_then(|d| {
                    Path::new(&from_path)
                        .file_name()
                        .map(|n| d.join(n).to_string_lossy().to_string())
                });
                out.push(PathSourceItem {
                    item_id: item.id,
                    from_path,
                    is_itemfile: false,
                    is_hardlink_entry,
                    is_dir: item_is_dir,
                    is_abstract_item: false,
                    display_name: None,
                    default_filename: None,
                    default_to_path,
                });
            }
            continue;
        }
        let Some(itemfile_path) =
            tag_value(item, SType::Itemfile).filter(|v| !v.is_empty())
        else {
            continue;
        };
        let fname = item_copy_filename(item).or_else(|| {
            Path::new(&itemfile_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
        });
        let default_to_path = dest_dir
            .zip(fname)
            .map(|(d, name)| d.join(name).to_string_lossy().to_string());
        out.push(PathSourceItem {
            item_id: item.id,
            from_path: itemfile_path,
            is_itemfile: true,
            is_hardlink_entry: false,
            is_dir: false,
            is_abstract_item: false,
            display_name: None,
            default_filename: None,
            default_to_path,
        });
    }
    out
}

pub fn count_unrelocatable_items(items: &[Item]) -> usize {
    let path_type = TagType::Base(SType::Path);
    items
        .iter()
        .filter(|item| match item.item_kind {
            ItemKind::Item => false,
            ItemKind::File => {
                let has_path = item.tags.entries.iter().any(|e| {
                    e.typed_tag.tag_type() == path_type
                        && !e.typed_tag.label.as_str().is_empty()
                });
                let has_itemfile = tag_value(item, SType::Itemfile)
                    .is_some_and(|v| !v.is_empty());
                !has_path && !has_itemfile
            }
            ItemKind::Tag | ItemKind::Type | ItemKind::Volatile => true,
        })
        .count()
}

pub fn is_relocate_tag(tag_type: &TagType) -> bool {
    matches!(
        tag_type,
        TagType::Base(
            SType::Path
                | SType::Parentdir
                | SType::Filename
                | SType::Stem
                | SType::Extension
        )
    )
}

pub fn relocate_initial_focus(tag_type: &TagType) -> InitialFocus {
    match tag_type {
        TagType::Base(SType::Parentdir) => InitialFocus::Dir,
        TagType::Base(SType::Stem | SType::Filename) => InitialFocus::Stem,
        TagType::Base(SType::Extension) => InitialFocus::Ext,
        _ => InitialFocus::FullPath,
    }
}

#[cfg(test)]
mod tests;
