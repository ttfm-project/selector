use std::path::{Path, PathBuf};

use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind};

use crate::domain::tags::{escape_ttql_quoted, is_dir, item_path, tag_value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirDropAnalysis {
    pub dest_dir: PathBuf,
    pub move_relocate_ids: Vec<ItemId>,
    pub move_itemfile_targets: Vec<(ItemId, PathBuf)>,
    pub move_abstract_item_ids: Vec<ItemId>,
    pub copy_source_ids: Vec<ItemId>,
    pub skipped_non_file_count: usize,
}

impl DirDropAnalysis {
    pub fn can_move(&self) -> bool {
        !self.move_relocate_ids.is_empty()
            || !self.move_itemfile_targets.is_empty()
            || !self.move_abstract_item_ids.is_empty()
    }

    pub fn can_copy(&self) -> bool {
        !self.copy_source_ids.is_empty()
    }

    pub fn has_file_action(&self) -> bool {
        self.can_move() || self.can_copy()
    }
}

/// Return the destination filename to use when copying `item` into a folder.
pub fn item_copy_filename(item: &Item) -> Option<String> {
    if let Some(name) = tag_value(item, SType::Filename) {
        if !name.is_empty() {
            return Some(name);
        }
    }
    item_path(item)
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
}

fn non_empty_itemfile(item: &Item) -> Option<PathBuf> {
    tag_value(item, SType::Itemfile)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Classify items dropped onto a single directory target into move/copy sets.
pub fn analyze_dir_drop(
    from_items: &[Item],
    to_items: &[Item],
) -> Option<DirDropAnalysis> {
    let [dest] = to_items else {
        return None;
    };
    if dest.item_kind != ItemKind::File || !is_dir(dest) {
        return None;
    }
    let dest_dir = item_path(dest)?;
    let mut analysis = DirDropAnalysis {
        dest_dir: dest_dir.clone(),
        move_relocate_ids: Vec::new(),
        move_itemfile_targets: Vec::new(),
        move_abstract_item_ids: Vec::new(),
        copy_source_ids: Vec::new(),
        skipped_non_file_count: 0,
    };
    for item in from_items {
        if item.id == dest.id {
            continue;
        }
        if item.item_kind == ItemKind::Item {
            analysis.move_abstract_item_ids.push(item.id);
            continue;
        }
        if item.item_kind != ItemKind::File {
            analysis.skipped_non_file_count += 1;
            continue;
        }
        if let Some(ip) = non_empty_itemfile(item) {
            let fname = item_copy_filename(item).or_else(|| {
                ip.file_name().map(|n| n.to_string_lossy().to_string())
            });
            let Some(filename) = fname else {
                analysis.skipped_non_file_count += 1;
                continue;
            };
            analysis
                .move_itemfile_targets
                .push((item.id, dest_dir.join(filename)));
            analysis.copy_source_ids.push(item.id);
            continue;
        }
        let Some(src_path) = item_path(item) else {
            analysis.skipped_non_file_count += 1;
            continue;
        };
        if is_dir(item) && dest_dir.starts_with(&src_path) {
            continue;
        }
        analysis.copy_source_ids.push(item.id);
        let same_parent = src_path.parent() == Some(dest_dir.as_path());
        if !same_parent {
            analysis.move_relocate_ids.push(item.id);
        }
    }
    Some(analysis)
}

#[cfg(test)]
pub fn build_parentdir_edit(dest_dir: &Path) -> String {
    let escaped = escape_ttql_quoted(&dest_dir.to_string_lossy(), false);
    format!("parentdir:\"{escaped}\"")
}

pub fn build_restore_path_edit(dest_path: &Path) -> String {
    let escaped = escape_ttql_quoted(&dest_path.to_string_lossy(), false);
    format!("path:\"{escaped}\"")
}

#[cfg(test)]
pub fn build_copy_new_target(dest_dir: &Path, filename: &str) -> String {
    let full = dest_dir.join(filename);
    let escaped = escape_ttql_quoted(&full.to_string_lossy(), false);
    format!("new:::\"{escaped}\"")
}

pub fn copy_type_query(inherit_tags: bool) -> &'static str {
    if inherit_tags {
        "*:"
    } else {
        "path: | itemfile:"
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    use super::{
        analyze_dir_drop, build_copy_new_target, build_parentdir_edit,
        build_restore_path_edit, copy_type_query, item_copy_filename,
    };

    fn mk_file(id: i64, parent: &str, filename: &str) -> Item {
        let mut item = Item::new_empty(ItemId::Stored(id), ItemKind::File);
        let full = Path::new(parent).join(filename);
        item.tags.push(
            TypedTag::new(SType::Path, full.to_string_lossy().to_string()),
            Origin::File,
        );
        item.tags
            .push(TypedTag::new(SType::Parentdir, parent), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Filename, filename), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Name, filename), Origin::File);
        item
    }

    fn mk_dir(id: i64, parent: &str, name: &str) -> Item {
        let mut item = mk_file(id, parent, name);
        item.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::File);
        item
    }

    fn mk_itemfile(id: i64, path: &str, filename: &str) -> Item {
        let mut item = Item::new_empty(ItemId::Stored(id), ItemKind::File);
        item.tags
            .push(TypedTag::new(SType::Itemfile, path), Origin::Builtin);
        item.tags
            .push(TypedTag::new(SType::Filename, filename), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Name, filename), Origin::Builtin);
        item
    }

    fn mk_abstract(id: i64, name: &str) -> Item {
        let mut item = Item::new_empty(ItemId::Stored(id), ItemKind::Item);
        item.tags
            .push(TypedTag::new(SType::Name, name), Origin::User);
        item
    }

    #[test]
    fn analyze_dir_drop_returns_none_for_non_dir_or_multi_target() {
        let f1 = mk_file(1, "/tmp/src", "a.txt");
        let f2 = mk_file(2, "/tmp/src", "b.txt");
        let d1 = mk_dir(10, "/tmp", "dest");
        let d2 = mk_dir(11, "/tmp", "dest2");

        assert!(analyze_dir_drop(&[f1.clone()], &[f2]).is_none());
        assert!(analyze_dir_drop(&[f1.clone()], &[d1, d2]).is_none());
        assert!(analyze_dir_drop(&[f1], &[]).is_none());
    }

    #[test]
    fn analyze_dir_drop_classifies_move_copy_same_parent_ancestor_and_abstract()
    {
        let dest = mk_dir(10, "/tmp", "dest");
        let nested_dest = mk_dir(11, "/tmp/dest", "sub");

        let normal = mk_file(1, "/tmp/src", "a.txt");
        let already = mk_file(2, "/tmp/dest", "same.txt");
        let housed = mk_itemfile(3, "/villa/itemfile/3/memo.md", "memo.md");
        let abs = mk_abstract(4, "note");
        let child_dir = mk_dir(5, "/tmp/src", "child");
        let tag_def = Item::new_empty(ItemId::Stored(6), ItemKind::Tag);

        let res = analyze_dir_drop(
            &[
                normal.clone(),
                already.clone(),
                housed.clone(),
                abs.clone(),
                child_dir.clone(),
                tag_def,
                dest.clone(),
            ],
            &[dest.clone()],
        )
        .expect("single dir target");

        assert_eq!(res.dest_dir, PathBuf::from("/tmp/dest"));
        assert_eq!(
            res.move_relocate_ids,
            vec![ItemId::Stored(1), ItemId::Stored(5)]
        );
        assert_eq!(
            res.move_itemfile_targets,
            vec![(ItemId::Stored(3), PathBuf::from("/tmp/dest/memo.md"))]
        );
        assert_eq!(res.move_abstract_item_ids, vec![ItemId::Stored(4)]);
        assert_eq!(
            res.copy_source_ids,
            vec![
                ItemId::Stored(1),
                ItemId::Stored(2),
                ItemId::Stored(3),
                ItemId::Stored(5),
            ]
        );
        assert_eq!(res.skipped_non_file_count, 1);
        assert!(res.can_move());
        assert!(res.can_copy());
        assert!(res.has_file_action());

        let ancestor_res =
            analyze_dir_drop(&[dest], &[nested_dest]).expect("nested dir");
        assert!(ancestor_res.move_relocate_ids.is_empty());
        assert!(ancestor_res.copy_source_ids.is_empty());
        assert!(!ancestor_res.has_file_action());

        let only_same =
            analyze_dir_drop(&[already], &[mk_dir(10, "/tmp", "dest")])
                .expect("single dir");
        assert!(!only_same.can_move());
        assert!(only_same.can_copy());
        assert!(only_same.has_file_action());

        let only_abs = analyze_dir_drop(&[abs], &[mk_dir(10, "/tmp", "dest")])
            .expect("single dir");
        assert!(only_abs.can_move());
        assert!(!only_abs.can_copy());
        assert!(only_abs.has_file_action());
        assert_eq!(only_abs.move_abstract_item_ids, vec![ItemId::Stored(4)]);
        assert_eq!(only_abs.skipped_non_file_count, 0);
    }

    #[test]
    fn dir_drop_edit_builders_quote_and_escape_paths() {
        assert_eq!(
            build_parentdir_edit(Path::new("/tmp/my \"dir\"")),
            "parentdir:\"/tmp/my \\\"dir\\\"\""
        );
        assert_eq!(
            build_restore_path_edit(Path::new("/tmp/a b/c.txt")),
            "path:\"/tmp/a b/c.txt\""
        );
        assert_eq!(
            build_copy_new_target(Path::new("/tmp/a b"), "x\"y.txt"),
            "new:::\"/tmp/a b/x\\\"y.txt\""
        );
        assert_eq!(copy_type_query(true), "*:");
        assert_eq!(copy_type_query(false), "path: | itemfile:");

        let housed = mk_itemfile(3, "/villa/itemfile/3/memo.md", "memo.md");
        assert_eq!(item_copy_filename(&housed).as_deref(), Some("memo.md"));
        let normal = mk_file(1, "/tmp", "photo.png");
        assert_eq!(item_copy_filename(&normal).as_deref(), Some("photo.png"));
    }
}
