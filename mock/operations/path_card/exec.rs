use std::path::{Path, PathBuf};

use anyhow::Result;
use ttfm::edit::confirm::{
    ConfirmPrompt, ConfirmSummary, ConflictChoice, HardlinkChoice,
    IncludeDirChoice, NonEmptyDirChoice, ReplaceChoice, TargetConflict,
};
use ttfm::edit::{FsMove, QueryType, WriteOptions};
use ttfm::itemfile::PlannedVilla;
use ttfm::types::{ItemId, Label, SType};
use ttfm::{TagType, TypedTag};

use super::{OpKind, PathCardPlan};
use crate::domain::db::Db;
use crate::domain::tags::{
    escape_ttql_quoted, id_query, tag_exact_search_query,
};
use crate::kit::dialogs::Prompt;
use crate::kit::overlay::Modal;
use crate::operations::dir_drop::{build_restore_path_edit, copy_type_query};

fn build_copy_target_expr(dest_path: &Path) -> String {
    let escaped = escape_ttql_quoted(&dest_path.to_string_lossy(), false);
    format!("new:::\"{escaped}\"")
}

struct PathCardPrompt<'a> {
    modal: &'a Modal,
    allow_mkdir: bool,
    allow_add_index: bool,
    allow_overwrite: bool,
    hardlink_from: Option<&'a Path>,
}

impl ConfirmPrompt for PathCardPrompt<'_> {
    fn ask_confirmation(&mut self, _summary: &ConfirmSummary) -> Result<bool> {
        Ok(true)
    }

    fn ask_replace_resolution(
        &mut self,
        item: &ItemId,
        tag_type: &TagType,
        candidates: &[Label],
    ) -> Result<ReplaceChoice> {
        Prompt(self.modal).ask_replace_resolution(item, tag_type, candidates)
    }

    fn ask_conflict_resolution(
        &mut self,
        item: &ItemId,
        target: &Path,
        conflict: TargetConflict,
    ) -> Result<ConflictChoice> {
        if self.allow_overwrite && conflict.can_overwrite() {
            return Ok(ConflictChoice::Overwrite);
        }
        Prompt(self.modal).ask_conflict_resolution(item, target, conflict)
    }

    fn ask_hardlink_resolution(
        &mut self,
        item: &ItemId,
        moves: &[FsMove],
    ) -> Result<HardlinkChoice> {
        if let Some(from) = self.hardlink_from {
            let from_canon = std::fs::canonicalize(from).ok();
            let indices: Vec<usize> = moves
                .iter()
                .enumerate()
                .filter(|(_, m)| {
                    m.from == from
                        || from_canon.as_ref().is_some_and(|fc| {
                            std::fs::canonicalize(&m.from).ok().as_ref()
                                == Some(fc)
                        })
                })
                .map(|(i, _)| i)
                .collect();
            if !indices.is_empty() {
                return Ok(HardlinkChoice::Selected(indices));
            }
        }
        Prompt(self.modal).ask_hardlink_resolution(item, moves)
    }

    fn ask_mkdir_confirmation(&mut self, _dir: &Path) -> Result<bool> {
        Ok(self.allow_mkdir)
    }

    fn ask_index_confirmation(&mut self, _dir: &Path) -> Result<bool> {
        Ok(self.allow_add_index)
    }

    fn ask_villa_confirmation(&mut self, villa: &PlannedVilla) -> Result<bool> {
        Prompt(self.modal).ask_villa_confirmation(villa)
    }

    fn ask_non_empty_dir_delete(
        &mut self,
        item: &ItemId,
        dir: &Path,
        file_count: usize,
    ) -> Result<NonEmptyDirChoice> {
        Prompt(self.modal).ask_non_empty_dir_delete(item, dir, file_count)
    }

    fn ask_include_dir(
        &mut self,
        dirs: &[PathBuf],
    ) -> Result<IncludeDirChoice> {
        Prompt(self.modal).ask_include_dir(dirs)
    }
}

fn pure_dir_move_key(op: &super::PlannedPathOp) -> Option<(PathBuf, bool)> {
    if op.is_hardlink_entry || op.is_abstract_item || op.is_itemfile {
        return None;
    }
    let from_name = op.from.file_name()?;
    let to_name = op.to.file_name()?;
    if from_name != to_name {
        return None;
    }
    let parent = op.to.parent()?;
    Some((parent.to_path_buf(), op.overwrite))
}

fn build_parentdir_edit(dest_dir: &Path) -> String {
    let escaped = escape_ttql_quoted(&dest_dir.to_string_lossy(), false);
    format!("parentdir:\"{escaped}\"")
}

fn ops_overlap(a: &super::PlannedPathOp, b: &super::PlannedPathOp) -> bool {
    a.from == b.from || a.from == b.to || a.to == b.from || a.to == b.to
}

fn collect_pure_dir_batch(
    active: &[&super::PlannedPathOp],
    done: &[bool],
    start: usize,
    dest_dir: &Path,
    overwrite: bool,
) -> Vec<usize> {
    let mut batch = vec![start];
    let mut skipped: Vec<usize> = Vec::new();
    for j in (start + 1)..active.len() {
        if done[j] {
            continue;
        }
        let matches = pure_dir_move_key(active[j])
            .is_some_and(|(d, ov)| d == dest_dir && ov == overwrite);
        if !matches {
            skipped.push(j);
            continue;
        }
        let blocked_by_skipped =
            skipped.iter().any(|&k| ops_overlap(active[k], active[j]));
        let blocked_by_batch =
            batch.iter().any(|&b| ops_overlap(active[b], active[j]));
        if blocked_by_skipped || blocked_by_batch {
            skipped.push(j);
            continue;
        }
        batch.push(j);
    }
    batch
}

/// Execute a confirmed `PathCardPlan` against `db`.
pub fn execute_path_card_plan(
    db: &Db,
    modal: &Modal,
    plan: &PathCardPlan,
) -> Result<usize, String> {
    if !plan.refresh_replaced_paths.is_empty() {
        db.register(&plan.refresh_replaced_paths)
            .map_err(|e| format!("index の更新に失敗しました: {e}"))?;
    }
    let active: Vec<&super::PlannedPathOp> = plan
        .items
        .iter()
        .filter(|op| {
            !op.skip
                && !(plan.op == OpKind::Copy && op.is_abstract_item)
                && !(plan.op == OpKind::Move
                    && !op.is_itemfile
                    && !op.is_abstract_item
                    && op.from == op.to)
        })
        .collect();
    let mut done = vec![false; active.len()];
    let mut executed = 0usize;
    let opts = WriteOptions::interactive;
    for i in 0..active.len() {
        if done[i] {
            continue;
        }
        if plan.op == OpKind::Move {
            if let Some((dest_dir, overwrite)) = pure_dir_move_key(active[i]) {
                let batch = collect_pure_dir_batch(
                    &active, &done, i, &dest_dir, overwrite,
                );
                if batch.len() >= 2 {
                    let ids: Vec<ItemId> =
                        batch.iter().map(|&idx| active[idx].item_id).collect();
                    let mut prompt = PathCardPrompt {
                        modal,
                        allow_mkdir: plan.allow_mkdir,
                        allow_add_index: plan.allow_add_index,
                        allow_overwrite: overwrite,
                        hardlink_from: None,
                    };
                    let search = id_query(&ids);
                    let edit = build_parentdir_edit(&dest_dir);
                    let r = db
                        .edit_with_options(
                            &search,
                            Some(&edit),
                            QueryType::Tag,
                            opts(),
                            &mut prompt,
                        )
                        .map_err(|e| format!("移動に失敗しました: {e}"))?;
                    executed += r.updated + r.fs_ops + r.new_items;
                    for idx in batch {
                        done[idx] = true;
                    }
                    continue;
                }
            }
        }
        done[i] = true;
        let op = active[i];
        let mut prompt = PathCardPrompt {
            modal,
            allow_mkdir: plan.allow_mkdir,
            allow_add_index: plan.allow_add_index,
            allow_overwrite: op.overwrite,
            hardlink_from: op.is_hardlink_entry.then_some(op.from.as_path()),
        };
        let search = id_query(&[op.item_id]);
        let res = match plan.op {
            OpKind::Move if op.is_hardlink_entry => {
                let old_tag = TypedTag::new(
                    SType::Path,
                    op.from.to_string_lossy().into_owned(),
                );
                let old_q = format!(
                    "({}) & {}",
                    search,
                    tag_exact_search_query(&old_tag)
                );
                let new_q = build_restore_path_edit(&op.to);
                db.replace_with_options(&old_q, &new_q, opts(), &mut prompt)
                    .map_err(|e| format!("移動に失敗しました: {e}"))
            }
            OpKind::Move => {
                let edit = build_restore_path_edit(&op.to);
                db.edit_with_options(
                    &search,
                    Some(&edit),
                    QueryType::Tag,
                    opts(),
                    &mut prompt,
                )
                .map_err(|e| format!("移動に失敗しました: {e}"))
            }
            OpKind::Copy => {
                let tq = copy_type_query(plan.inherit_tags);
                let target = build_copy_target_expr(&op.to);
                db.decal_with_options(&search, tq, &target, opts(), &mut prompt)
                    .map_err(|e| format!("コピーに失敗しました: {e}"))
            }
        };
        match res {
            Ok(r) => {
                executed += r.updated + r.fs_ops + r.new_items;
            }
            Err(err) => {
                return Err(err);
            }
        }
    }
    Ok(executed)
}
