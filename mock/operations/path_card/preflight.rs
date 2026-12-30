use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use ttfm::edit::confirm::TargetConflict;

use super::env::PathEnv;
use super::path_parts::{
    can_enable_serial_for, count_captures, count_parts_captures,
    display_basename, drv_exists, expand_to_from_parts, format_ext_on_commit,
    has_windows_drive_prefix, is_descendant_path, join_dir_and_name,
    match_from_parts, max_capture_ref, max_parts_capture_ref, normalize_path,
    parent_dir_of, parts_has_glob, serial_width, split_filename,
    split_path_with_mounts, split_segments, validate_file_parts,
    validate_file_parts_multi, PathParts,
};
use super::{
    OpKind, PathCardPlan, PathConflictChoice, PathSourceItem, PlannedPathOp,
    SerialSep,
};
use crate::operations::new_item::PROVISIONAL_ITEM_NAME;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditSide {
    From,
    To,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ErrorField {
    Drv,
    Dir,
    Stem,
    Ext,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ValidationError {
    pub(super) side: EditSide,
    pub(super) field: ErrorField,
    pub(super) message: String,
}

impl ValidationError {
    pub(super) fn new(
        side: EditSide,
        field: ErrorField,
        message: impl Into<String>,
    ) -> Self {
        Self {
            side,
            field,
            message: message.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChecklistRowKind {
    ExtraErr,
    From,
    Conflict,
    Dir,
    OutsideIndex,
    Replaced,
    Inherit,
}

pub(super) fn checklist_row_order(
    state: &PreflightState,
) -> [ChecklistRowKind; 7] {
    let mut rows = [
        ChecklistRowKind::ExtraErr,
        ChecklistRowKind::From,
        ChecklistRowKind::Conflict,
        ChecklistRowKind::Dir,
        ChecklistRowKind::OutsideIndex,
        ChecklistRowKind::Replaced,
        ChecklistRowKind::Inherit,
    ];
    let rank = |kind: ChecklistRowKind| -> u8 {
        match kind {
            ChecklistRowKind::ExtraErr => {
                if state.extra_error_message.is_some() {
                    0
                } else {
                    1
                }
            }
            ChecklistRowKind::From => {
                if !state.from_ok {
                    0
                } else {
                    1
                }
            }
            ChecklistRowKind::Conflict => match state.conflict_kind {
                Some(k) if !state.is_multi && !k.can_overwrite() => 0,
                _ => 1,
            },
            ChecklistRowKind::Dir
            | ChecklistRowKind::OutsideIndex
            | ChecklistRowKind::Replaced
            | ChecklistRowKind::Inherit => 1,
        }
    };
    rows.sort_by_key(|&k| rank(k));
    rows
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MultiItemOutcome {
    pub(super) source_idx: usize,
    pub(super) from: String,
    pub(super) to: Option<String>,
    pub(super) conflict: Option<TargetConflict>,
    pub(super) serial_to: Option<String>,
    pub(super) rename_to: Option<String>,
    pub(super) matched: bool,
    pub(super) included: bool,
    pub(super) missing_from: bool,
    pub(super) is_abstract_item: bool,
    pub(super) display_label: String,
}

impl MultiItemOutcome {
    pub(super) fn is_active(&self) -> bool {
        self.matched && self.included
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MultiPreviewRow {
    pub(super) source_idx: usize,
    pub(super) from: String,
    pub(super) to: String,
    pub(super) warn: bool,
    pub(super) err: bool,
    pub(super) dim: bool,
    pub(super) same_path: bool,
    pub(super) missing_from: bool,
    pub(super) from_readonly: bool,
    pub(super) matched: bool,
    pub(super) included: bool,
    pub(super) has_conflict: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MultiPreview {
    pub(super) common_dir: Option<String>,
    pub(super) rows: Vec<MultiPreviewRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PreflightState {
    pub(super) hard_error: Option<ValidationError>,
    pub(super) no_change: bool,
    pub(super) show_dir_row: bool,
    pub(super) from_ok: bool,
    pub(super) from_label: String,
    pub(super) extra_error_message: Option<String>,
    pub(super) conflict_kind: Option<TargetConflict>,
    pub(super) conflict_count: usize,
    pub(super) conflict_key: Option<String>,
    pub(super) conflict_prefix: String,
    pub(super) conflict_label: String,
    pub(super) missing_dir_key: Option<String>,
    pub(super) dir_label: String,
    pub(super) outside_index_key: Option<String>,
    pub(super) replaced_key: Option<String>,
    pub(super) is_multi: bool,
    pub(super) multi_items: Vec<MultiItemOutcome>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct WarnFields {
    pub(super) drv: bool,
    pub(super) dir: bool,
    pub(super) full: bool,
}

pub(super) fn warning_fields_for_to(
    preflight: &PreflightState,
    consent: &ConsentState,
    to_parts: &PathParts,
) -> WarnFields {
    let mut warn = WarnFields::default();
    if preflight.missing_dir_key.is_some() && !consent.mkdir_consented {
        if to_parts.dir.trim().is_empty() {
            warn.drv = true;
        } else {
            warn.dir = true;
        }
    }
    if preflight.conflict_key.is_some()
        && consent.conflict_choice.is_none()
        && preflight.conflict_kind.is_some_and(|k| k.can_overwrite())
    {
        warn.full = true;
    }
    warn
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ConsentState {
    pub(super) conflict_key: Option<String>,
    pub(super) conflict_choice: Option<PathConflictChoice>,
    pub(super) missing_dir_key: Option<String>,
    pub(super) mkdir_consented: bool,
    pub(super) outside_index_key: Option<String>,
    pub(super) outside_index_consented: bool,
    pub(super) replaced_key: Option<String>,
    pub(super) replaced_consented: bool,
}

fn supports_conflict_rename(preflight: &PreflightState) -> bool {
    preflight.is_multi
        && matches!(
            preflight.conflict_kind,
            Some(
                TargetConflict::Exists
                    | TargetConflict::Irreplaceable
                    | TargetConflict::Used
            )
        )
}

impl ConsentState {
    pub(super) fn sync_with(&mut self, preflight: &PreflightState) {
        if self.conflict_key != preflight.conflict_key {
            self.conflict_key = preflight.conflict_key.clone();
            self.conflict_choice = supports_conflict_rename(preflight)
                .then_some(PathConflictChoice::Rename);
        } else {
            if !preflight.is_multi
                && self.conflict_choice == Some(PathConflictChoice::Skip)
            {
                self.conflict_choice = None;
            }
            if self.conflict_choice == Some(PathConflictChoice::Overwrite)
                && preflight.conflict_kind.is_some_and(|k| !k.can_overwrite())
            {
                self.conflict_choice = None;
            }
            if self.conflict_choice == Some(PathConflictChoice::Rename)
                && !supports_conflict_rename(preflight)
            {
                self.conflict_choice = None;
            }
        }
        if self.missing_dir_key != preflight.missing_dir_key {
            self.missing_dir_key = preflight.missing_dir_key.clone();
            self.mkdir_consented = false;
        }
        if self.outside_index_key != preflight.outside_index_key {
            self.outside_index_key = preflight.outside_index_key.clone();
            self.outside_index_consented = false;
        }
        if self.replaced_key != preflight.replaced_key {
            self.replaced_key = preflight.replaced_key.clone();
            self.replaced_consented = false;
        }
    }

    pub(super) fn can_execute(&self, preflight: &PreflightState) -> bool {
        if preflight.hard_error.is_some() || preflight.no_change {
            return false;
        }
        if !preflight.is_multi
            && preflight.conflict_kind.is_some_and(|k| !k.can_overwrite())
        {
            return false;
        }
        let conflict_ok =
            preflight.conflict_key.is_none() || self.conflict_choice.is_some();
        let mkdir_ok =
            preflight.missing_dir_key.is_none() || self.mkdir_consented;
        let outside_ok = preflight.outside_index_key.is_none()
            || self.outside_index_consented;
        let replaced_ok =
            preflight.replaced_key.is_none() || self.replaced_consented;
        conflict_ok && mkdir_ok && outside_ok && replaced_ok
    }
}

pub(super) struct PreflightInput<'a> {
    pub(super) op: OpKind,
    pub(super) from_raw: &'a str,
    pub(super) to_raw: &'a str,
    pub(super) to_parts: &'a PathParts,
    pub(super) from_parts: &'a PathParts,
    pub(super) active_side: EditSide,
    pub(super) dir_only: bool,
    pub(super) source_is_dir: bool,
    pub(super) source_is_itemfile: bool,
    pub(super) source_is_abstract_item: bool,
    pub(super) source_paths: &'a [String],
    pub(super) source_abstract_flags: &'a [bool],
    pub(super) source_display_names: &'a [Option<String>],
    pub(super) source_default_filenames: &'a [Option<String>],
    pub(super) to_overrides: &'a [Option<String>],
    pub(super) row_included: &'a [bool],
    pub(super) serial_mode: bool,
    pub(super) serial_sep: SerialSep,
    pub(super) env: &'a dyn PathEnv,
}

pub(super) fn should_use_single_line_multi(rows: &[MultiPreviewRow]) -> bool {
    rows.iter()
        .all(|r| r.from.chars().count() + r.to.chars().count() <= 48)
}

pub(super) fn single_conflict_overwrite_label(prefix: &str) -> String {
    format!("{prefix}上書きします")
}

pub(super) fn single_conflict_error_label(
    kind: TargetConflict,
    prefix: &str,
    op: OpKind,
) -> String {
    if kind == TargetConflict::Irreplaceable {
        return "To に記載された path と同名の dir があります".to_string();
    }
    match op {
        OpKind::Move => format!("{prefix}移動できません"),
        OpKind::Copy => format!("{prefix}コピーできません"),
    }
}

pub(super) fn multi_skip_only_label(
    kind: TargetConflict,
    count: usize,
) -> String {
    match kind {
        TargetConflict::Duplicate | TargetConflict::Exists => {
            format!("重複する{count}件のToをSkipします")
        }
        TargetConflict::Irreplaceable => {
            format!("同名dirと衝突する{count}件のToをSkipします")
        }
        TargetConflict::Used => {
            format!("使用中の{count}件のToをSkipします")
        }
    }
}

pub(super) fn should_default_serial_on(
    preflight: &PreflightState,
    to_parts: &PathParts,
) -> bool {
    preflight.is_multi
        && preflight.conflict_kind == Some(TargetConflict::Duplicate)
        && can_enable_serial_for(to_parts, true)
}

pub(super) fn next_serial_path(
    target: &str,
    env: &dyn PathEnv,
    width: usize,
    sep: SerialSep,
) -> String {
    let width = width.max(2);
    let parent = parent_dir_of(target, false).unwrap_or_default();
    let filename = display_basename(target);
    let (stem, ext) = split_filename(&filename);
    let sep_str = sep.as_str();
    let mut n = 1usize;
    loop {
        let name = if ext.is_empty() {
            format!("{stem}{sep_str}{n:0width$}")
        } else {
            format!("{stem}{sep_str}{n:0width$}.{ext}")
        };
        let cand = join_dir_and_name(&parent, &name);
        if !env.is_taken(&cand) {
            return cand;
        }
        n += 1;
    }
}

#[cfg(test)]
pub(super) fn next_conflict_rename_path(
    target: &str,
    taken: &HashSet<String>,
) -> String {
    let parent = parent_dir_of(target, false).unwrap_or_default();
    let filename = display_basename(target);
    let (stem, ext) = split_filename(&filename);
    let mut n = 1usize;
    loop {
        let name = if ext.is_empty() {
            format!("{stem}_{n}")
        } else {
            format!("{stem}_{n}.{ext}")
        };
        let cand = join_dir_and_name(&parent, &name);
        if !taken.contains(&normalize_path(&cand)) {
            return cand;
        }
        n += 1;
    }
}

pub(super) fn next_serial_path_fast(
    target: &str,
    taken: &mut HashSet<String>,
    counters: &mut HashMap<(String, String, String), usize>,
    width: usize,
    sep: SerialSep,
    is_taken_fn: &impl Fn(&str) -> bool,
) -> String {
    let width = width.max(2);
    let parent = parent_dir_of(target, false).unwrap_or_default();
    let filename = display_basename(target);
    let (stem, ext) = split_filename(&filename);
    let key = (normalize_path(&parent), stem.clone(), ext.clone());
    let sep_str = sep.as_str();
    let mut n = counters.get(&key).copied().unwrap_or(1);
    loop {
        let name = if ext.is_empty() {
            format!("{stem}{sep_str}{n:0width$}")
        } else {
            format!("{stem}{sep_str}{n:0width$}.{ext}")
        };
        let cand = join_dir_and_name(&parent, &name);
        let norm = normalize_path(&cand);
        if !is_taken_fn(&cand) && taken.insert(norm) {
            counters.insert(key, n + 1);
            return cand;
        }
        n += 1;
    }
}

fn conflict_prefix_for(
    kind: TargetConflict,
    count: usize,
    is_multi: bool,
) -> String {
    if !is_multi {
        return match kind {
            TargetConflict::Exists => "既存ファイルがあるため".to_string(),
            TargetConflict::Irreplaceable => "同名 dir があるため".to_string(),
            TargetConflict::Used => "他ファイルで使用中のため".to_string(),
            TargetConflict::Duplicate => "出力先が重複するため".to_string(),
        };
    }
    match kind {
        TargetConflict::Exists => {
            format!("既存ファイルが {count} 件あるため")
        }
        TargetConflict::Irreplaceable => {
            format!("To の path と同名の dir が {count} 件あるため")
        }
        TargetConflict::Used => format!("使用中の出力先が {count} 件あるため"),
        TargetConflict::Duplicate => {
            format!("出力先が {count} 件重複するため")
        }
    }
}

fn conflict_kind_tag(kind: TargetConflict) -> &'static str {
    match kind {
        TargetConflict::Exists => "exists",
        TargetConflict::Irreplaceable => "irrep",
        TargetConflict::Used => "used",
        TargetConflict::Duplicate => "dup",
    }
}

fn expand_multi_items(input: &PreflightInput<'_>) -> Vec<MultiItemOutcome> {
    if input.source_paths.is_empty() {
        return Vec::new();
    }
    let mounts = input.env.drv_candidates();
    let has_from_glob = parts_has_glob(input.from_parts);
    let mut planned: Vec<(
        usize,
        String,
        Option<String>,
        bool,
        bool,
        bool,
        String,
    )> = Vec::with_capacity(input.source_paths.len());
    for (idx, src) in input.source_paths.iter().enumerate() {
        let is_abs = input
            .source_abstract_flags
            .get(idx)
            .copied()
            .unwrap_or(false);
        let included = input.row_included.get(idx).copied().unwrap_or(true);
        if is_abs {
            let name = input
                .source_display_names
                .get(idx)
                .and_then(|o| o.as_deref())
                .unwrap_or("item");
            let display_label = format!("({name})");
            let to = if input.op == OpKind::Copy {
                None
            } else if let Some(ov) =
                input.to_overrides.get(idx).and_then(|o| o.as_deref())
            {
                Some(ov.to_string())
            } else {
                let fname = input
                    .source_default_filenames
                    .get(idx)
                    .and_then(|o| o.as_deref())
                    .unwrap_or(PROVISIONAL_ITEM_NAME);
                let (stem, raw_ext) = split_filename(fname);
                let ext = if raw_ext.is_empty() {
                    String::new()
                } else {
                    format_ext_on_commit(&raw_ext)
                };
                let src_parts = PathParts {
                    drv: String::new(),
                    dir: String::new(),
                    stem,
                    ext,
                    windows_sep: false,
                };
                Some(expand_to_from_parts(
                    &src_parts,
                    input.to_parts,
                    &[],
                    false,
                ))
            };
            planned.push((
                idx,
                src.clone(),
                to,
                included,
                false,
                true,
                display_label,
            ));
            continue;
        }
        let src_parts = split_path_with_mounts(src, false, &mounts);
        let missing_from = !input.env.has_file(src) && !input.env.has_dir(src);
        let to = match_from_parts(&src_parts, input.from_parts).map(|caps| {
            if let Some(ov) =
                input.to_overrides.get(idx).and_then(|o| o.as_deref())
            {
                ov.to_string()
            } else {
                expand_to_from_parts(
                    &src_parts,
                    input.to_parts,
                    &caps,
                    has_from_glob,
                )
            }
        });
        planned.push((
            idx,
            src.clone(),
            to,
            included,
            missing_from,
            false,
            String::new(),
        ));
    }

    if input.serial_mode {
        let active_count = planned
            .iter()
            .filter(|(_, _, to, inc, _, _, _)| to.is_some() && *inc)
            .count();
        let width = serial_width(active_count);
        let mut taken: HashSet<String> = HashSet::new();
        let mut counters = HashMap::new();
        let mut outcomes = Vec::with_capacity(planned.len());
        let env = input.env;
        for (
            source_idx,
            from,
            to_opt,
            included,
            missing_from,
            is_abstract_item,
            display_label,
        ) in planned
        {
            let Some(to) = to_opt else {
                outcomes.push(MultiItemOutcome {
                    source_idx,
                    from,
                    to: None,
                    conflict: None,
                    serial_to: None,
                    rename_to: None,
                    matched: false,
                    included,
                    missing_from,
                    is_abstract_item,
                    display_label,
                });
                continue;
            };
            if !included {
                outcomes.push(MultiItemOutcome {
                    source_idx,
                    from,
                    to: Some(to),
                    conflict: None,
                    serial_to: None,
                    rename_to: None,
                    matched: true,
                    included: false,
                    missing_from,
                    is_abstract_item,
                    display_label,
                });
                continue;
            }
            let cand = next_serial_path_fast(
                &to,
                &mut taken,
                &mut counters,
                width,
                input.serial_sep,
                &|p| env.is_taken(p),
            );
            outcomes.push(MultiItemOutcome {
                source_idx,
                from,
                to: Some(to),
                conflict: None,
                serial_to: Some(cand),
                rename_to: None,
                matched: true,
                included: true,
                missing_from,
                is_abstract_item,
                display_label,
            });
        }
        return outcomes;
    }

    let mut source_counts: HashMap<String, usize> = HashMap::new();
    for (_, src, to, inc, _, is_abs, _) in &planned {
        if to.is_some() && *inc && !*is_abs && !src.is_empty() {
            *source_counts.entry(normalize_path(src)).or_insert(0) += 1;
        }
    }
    let mut reserved: HashSet<String> = HashSet::new();
    let mut outcomes = Vec::with_capacity(planned.len());
    for (
        source_idx,
        from,
        to_opt,
        included,
        missing_from,
        is_abstract_item,
        display_label,
    ) in planned
    {
        let Some(to) = to_opt else {
            outcomes.push(MultiItemOutcome {
                source_idx,
                from,
                to: None,
                conflict: None,
                serial_to: None,
                rename_to: None,
                matched: false,
                included,
                missing_from,
                is_abstract_item,
                display_label,
            });
            continue;
        };
        if !included {
            outcomes.push(MultiItemOutcome {
                source_idx,
                from,
                to: Some(to),
                conflict: None,
                serial_to: None,
                rename_to: None,
                matched: true,
                included: false,
                missing_from,
                is_abstract_item,
                display_label,
            });
            continue;
        }
        let norm_from = normalize_path(&from);
        let norm_to = normalize_path(&to);
        let used_by_other = match source_counts.get(&norm_to) {
            Some(&cnt) if norm_to != norm_from => cnt > 0,
            Some(&cnt) => cnt > 1,
            None => false,
        };
        let conflict = if !is_abstract_item
            && !norm_from.is_empty()
            && norm_to == norm_from
        {
            None
        } else if reserved.contains(&norm_to) {
            Some(TargetConflict::Duplicate)
        } else if used_by_other {
            Some(TargetConflict::Used)
        } else if input.env.has_dir(&to) {
            Some(TargetConflict::Irreplaceable)
        } else if input.env.has_file(&to) {
            Some(TargetConflict::Exists)
        } else {
            None
        };
        reserved.insert(norm_to);
        let rename_to = conflict.map(|_| {
            let mut n = 1usize;
            let parent = parent_dir_of(&to, false).unwrap_or_default();
            let filename = display_basename(&to);
            let (stem, ext) = split_filename(&filename);
            loop {
                let name = if ext.is_empty() {
                    format!("{stem}_{n}")
                } else {
                    format!("{stem}_{n}.{ext}")
                };
                let cand = join_dir_and_name(&parent, &name);
                let norm = normalize_path(&cand);
                if !reserved.contains(&norm) && !input.env.is_taken(&cand) {
                    reserved.insert(norm);
                    break cand;
                }
                n += 1;
            }
        });
        outcomes.push(MultiItemOutcome {
            source_idx,
            from,
            to: Some(to),
            conflict,
            serial_to: None,
            rename_to,
            matched: true,
            included: true,
            missing_from,
            is_abstract_item,
            display_label,
        });
    }
    outcomes
}

fn is_same_path(
    input: &PreflightInput<'_>,
    multi_items: &[MultiItemOutcome],
) -> bool {
    if !multi_items.is_empty() {
        let mut active_any = false;
        for item in multi_items {
            if !item.is_active() {
                continue;
            }
            if item.is_abstract_item {
                return false;
            }
            if let Some(to) = &item.to {
                active_any = true;
                let dest = if input.serial_mode {
                    item.serial_to.as_deref().unwrap_or(to)
                } else {
                    to
                };
                if normalize_path(dest) != normalize_path(&item.from) {
                    return false;
                }
            }
        }
        return active_any;
    }
    if input.source_is_itemfile || input.source_is_abstract_item {
        return false;
    }
    let from = normalize_path(input.from_raw);
    !from.is_empty() && from == normalize_path(input.to_raw)
}

fn evaluate_from(
    input: &PreflightInput<'_>,
    multi_items: &[MultiItemOutcome],
) -> (bool, String) {
    if !multi_items.is_empty() {
        let matched = multi_items.iter().filter(|it| it.matched).count();
        if matched == 0 {
            return (false, "From に一致するファイルがありません".to_string());
        }
        let active = multi_items.iter().filter(|it| it.is_active()).count();
        if active == 0 {
            return (false, "実行対象が選択されていません".to_string());
        }
        let missing = multi_items
            .iter()
            .filter(|it| it.is_active() && it.missing_from)
            .count();
        if missing > 0 {
            return (
                false,
                format!("From に存在しないファイルが {missing} 件あります"),
            );
        }
        if multi_items
            .iter()
            .filter(|it| it.is_active())
            .all(|it| it.is_abstract_item)
        {
            return (
                true,
                "From: 新規ファイル化（実ファイルなし）".to_string(),
            );
        }
        return (true, "From があります".to_string());
    }
    if input.source_is_abstract_item {
        return (true, "From: 新規ファイル化（実ファイルなし）".to_string());
    }
    let exists = if input.source_is_dir {
        input.env.has_dir(input.from_raw)
    } else {
        input.env.has_file(input.from_raw)
    };
    if exists {
        (true, "From があります".to_string())
    } else {
        (false, "From がありません".to_string())
    }
}

fn validate_extra_error(
    input: &PreflightInput<'_>,
    multi_items: &[MultiItemOutcome],
) -> Option<ValidationError> {
    let is_multi = !input.source_paths.is_empty();
    let mounts = input.env.drv_candidates();
    let all_abstract = is_multi
        && !input.source_abstract_flags.is_empty()
        && input.source_abstract_flags.iter().all(|&b| b);
    if !input.dir_only {
        if is_multi {
            if !all_abstract && input.active_side == EditSide::From {
                if let Some(err) =
                    validate_file_parts_multi(input.from_parts, EditSide::From)
                {
                    return Some(err);
                }
            }
            if let Some(err) =
                validate_file_parts_multi(input.to_parts, EditSide::To)
            {
                return Some(err);
            }
            if !all_abstract && input.active_side == EditSide::To {
                if let Some(err) =
                    validate_file_parts_multi(input.from_parts, EditSide::From)
                {
                    return Some(err);
                }
            }
        } else {
            if !input.source_is_abstract_item
                && input.active_side == EditSide::From
            {
                if let Some(err) =
                    validate_file_parts(input.from_parts, EditSide::From)
                {
                    return Some(err);
                }
            }
            if let Some(err) = validate_file_parts(input.to_parts, EditSide::To)
            {
                return Some(err);
            }
            if !input.source_is_abstract_item
                && input.active_side == EditSide::To
            {
                if let Some(err) =
                    validate_file_parts(input.from_parts, EditSide::From)
                {
                    return Some(err);
                }
            }
        }
    }
    if is_multi {
        if !input.to_parts.drv.trim().is_empty() {
            if !drv_exists(input.to_parts, input.env) {
                return Some(ValidationError::new(
                    EditSide::To,
                    ErrorField::Drv,
                    "drv がありません",
                ));
            }
        } else {
            let any_bad_drv = multi_items
                .iter()
                .filter(|it| it.is_active())
                .filter_map(|it| it.to.as_deref())
                .any(|p| {
                    !drv_exists(
                        &split_path_with_mounts(p, false, &mounts),
                        input.env,
                    )
                });
            if any_bad_drv {
                return Some(ValidationError::new(
                    EditSide::To,
                    ErrorField::Drv,
                    "drv がありません",
                ));
            }
        }
        match max_parts_capture_ref(input.to_parts) {
            Err(msg) => {
                return Some(ValidationError::new(
                    EditSide::To,
                    ErrorField::Full,
                    msg,
                ));
            }
            Ok(max_ref) if max_ref > 0 => {
                if parts_has_glob(input.from_parts) {
                    let cap_cnt = count_parts_captures(input.from_parts);
                    if max_ref > cap_cnt {
                        return Some(ValidationError::new(
                            EditSide::To,
                            ErrorField::Full,
                            format!(
                                "'{{{max_ref}}}' は From の '*' 数 \
                                 ({cap_cnt}) を超えています"
                            ),
                        ));
                    }
                } else if max_ref > 1 {
                    return Some(ValidationError::new(
                        EditSide::To,
                        ErrorField::Full,
                        format!(
                            "'{{{max_ref}}}' は使えません（From に '*' \
                             がないときは {{1}} のみ使えます）"
                        ),
                    ));
                }
            }
            Ok(_) => {}
        }
        return None;
    }
    if !drv_exists(input.to_parts, input.env) {
        return Some(ValidationError::new(
            EditSide::To,
            ErrorField::Drv,
            "drv がありません",
        ));
    }
    match max_capture_ref(input.to_raw) {
        Err(msg) => {
            return Some(ValidationError::new(
                EditSide::To,
                ErrorField::Full,
                msg,
            ));
        }
        Ok(max_ref) if max_ref > 0 && input.source_is_abstract_item => {
            return Some(ValidationError::new(
                EditSide::To,
                ErrorField::Full,
                "実ファイルがないため '{N}' 参照は使えません",
            ));
        }
        Ok(max_ref) if max_ref > 0 => {
            let cap_cnt = count_captures(input.from_raw);
            if max_ref > cap_cnt {
                return Some(ValidationError::new(
                    EditSide::To,
                    ErrorField::Full,
                    format!(
                        "'{{{max_ref}}}' は From の '*' 数 ({cap_cnt}) \
                         を超えています"
                    ),
                ));
            }
        }
        Ok(_) => {}
    }
    if input.source_is_dir && is_descendant_path(input.from_raw, input.to_raw) {
        return Some(ValidationError::new(
            EditSide::To,
            ErrorField::Full,
            "From の配下へは移動できません",
        ));
    }
    None
}

struct ConflictSummary {
    kind: Option<TargetConflict>,
    count: usize,
    key: Option<String>,
    prefix: String,
    label: String,
}

fn evaluate_conflict(
    input: &PreflightInput<'_>,
    multi_items: &[MultiItemOutcome],
    no_change: bool,
) -> ConflictSummary {
    if no_change || input.serial_mode {
        return ConflictSummary {
            kind: None,
            count: 0,
            key: None,
            prefix: String::new(),
            label: "既存ファイルはありません".to_string(),
        };
    }
    if !multi_items.is_empty() {
        let mut hits: Vec<(String, TargetConflict)> = multi_items
            .iter()
            .filter(|it| it.is_active())
            .filter_map(|it| {
                Some((normalize_path(it.to.as_ref()?), it.conflict?))
            })
            .collect();
        if hits.is_empty() {
            return ConflictSummary {
                kind: None,
                count: 0,
                key: None,
                prefix: String::new(),
                label: "既存ファイルはありません".to_string(),
            };
        }
        hits.sort_by(|a, b| a.0.cmp(&b.0));
        let kind = hits
            .iter()
            .find(|(_, k)| !k.can_overwrite())
            .map_or(TargetConflict::Exists, |(_, k)| *k);
        let count = hits.len();
        let prefix = conflict_prefix_for(kind, count, true);
        let paths: Vec<String> = hits.into_iter().map(|(p, _)| p).collect();
        let key = format!("{}:{}", conflict_kind_tag(kind), paths.join("\n"));
        return ConflictSummary {
            kind: Some(kind),
            count,
            key: Some(key),
            prefix,
            label: String::new(),
        };
    }
    let kind = if input.source_is_dir {
        input
            .env
            .is_taken(input.to_raw)
            .then_some(TargetConflict::Irreplaceable)
    } else if input.env.has_dir(input.to_raw) {
        Some(TargetConflict::Irreplaceable)
    } else if input.env.has_file(input.to_raw) {
        Some(TargetConflict::Exists)
    } else {
        None
    };
    let Some(kind) = kind else {
        return ConflictSummary {
            kind: None,
            count: 0,
            key: None,
            prefix: String::new(),
            label: "既存ファイルはありません".to_string(),
        };
    };
    let prefix = conflict_prefix_for(kind, 1, false);
    let key = format!(
        "{}:{}",
        conflict_kind_tag(kind),
        normalize_path(input.to_raw)
    );
    ConflictSummary {
        kind: Some(kind),
        count: 1,
        key: Some(key),
        prefix,
        label: String::new(),
    }
}

fn target_parent_dirs(
    input: &PreflightInput<'_>,
    multi_items: &[MultiItemOutcome],
) -> Vec<String> {
    if !multi_items.is_empty() {
        let mut seen = Vec::new();
        for item in multi_items {
            if !item.is_active() {
                continue;
            }
            let Some(to) = &item.to else {
                continue;
            };
            let Some(dir) = parent_dir_of(to, false) else {
                continue;
            };
            let norm = normalize_path(&dir);
            if !seen.contains(&norm) {
                seen.push(norm);
            }
        }
        seen.sort();
        return seen;
    }
    parent_dir_of(input.to_raw, input.dir_only)
        .into_iter()
        .map(|d| normalize_path(&d))
        .collect()
}

fn evaluate_target_dir(
    target_dirs: &[String],
    env: &dyn PathEnv,
    to_drv_ok: bool,
) -> (Option<String>, String) {
    if !to_drv_ok {
        return (None, String::new());
    }
    if target_dirs.is_empty() {
        return (Some(String::new()), "dir がないため作成します".to_string());
    }
    let missing: Vec<String> = target_dirs
        .iter()
        .filter(|d| !env.has_dir(d))
        .cloned()
        .collect();
    if missing.is_empty() {
        (None, "dir があります".to_string())
    } else {
        (
            Some(missing.join("\n")),
            "dir がないため作成します".to_string(),
        )
    }
}

fn evaluate_outside_index(
    target_dirs: &[String],
    env: &dyn PathEnv,
    to_drv_ok: bool,
) -> Option<String> {
    if !to_drv_ok {
        return None;
    }
    let outside: Vec<String> = target_dirs
        .iter()
        .filter(|d| env.is_outside_index(d))
        .cloned()
        .collect();
    (!outside.is_empty()).then(|| outside.join("\n"))
}

fn evaluate_replaced(
    input: &PreflightInput<'_>,
    multi_items: &[MultiItemOutcome],
) -> Option<String> {
    if !multi_items.is_empty() {
        let replaced: Vec<String> = multi_items
            .iter()
            .filter(|it| {
                it.is_active()
                    && !it.is_abstract_item
                    && input.env.is_replaced(&it.from)
            })
            .map(|it| normalize_path(&it.from))
            .collect();
        return (!replaced.is_empty()).then(|| replaced.join("\n"));
    }
    if input.source_is_abstract_item {
        return None;
    }
    input
        .env
        .is_replaced(input.from_raw)
        .then(|| normalize_path(input.from_raw))
}

pub(super) fn evaluate_preflight(input: &PreflightInput<'_>) -> PreflightState {
    let multi_items = expand_multi_items(input);
    let no_change = is_same_path(input, &multi_items);
    let mounts = input.env.drv_candidates();
    let to_drv_ok =
        if !multi_items.is_empty() && input.to_parts.drv.trim().is_empty() {
            multi_items
                .iter()
                .filter(|it| it.is_active())
                .filter_map(|it| it.to.as_deref())
                .all(|p| {
                    drv_exists(
                        &split_path_with_mounts(p, false, &mounts),
                        input.env,
                    )
                })
        } else {
            drv_exists(input.to_parts, input.env)
        };
    let (from_ok, from_label) = evaluate_from(input, &multi_items);
    let extra_error = validate_extra_error(input, &multi_items);
    let extra_error_message = extra_error.as_ref().map(|e| e.message.clone());
    let hard_error = extra_error.or_else(|| {
        (!from_ok).then(|| {
            let field = if !multi_items.is_empty()
                || drv_exists(input.from_parts, input.env)
            {
                ErrorField::Full
            } else {
                ErrorField::Drv
            };
            ValidationError::new(EditSide::From, field, from_label.clone())
        })
    });
    let conflict = evaluate_conflict(input, &multi_items, no_change);
    let target_dirs = target_parent_dirs(input, &multi_items);
    let (missing_dir_key, dir_label) =
        evaluate_target_dir(&target_dirs, input.env, to_drv_ok);
    let outside_index_key =
        evaluate_outside_index(&target_dirs, input.env, to_drv_ok);
    let replaced_key = evaluate_replaced(input, &multi_items);
    PreflightState {
        hard_error,
        no_change,
        show_dir_row: to_drv_ok,
        from_ok,
        from_label,
        extra_error_message,
        conflict_kind: conflict.kind,
        conflict_count: conflict.count,
        conflict_key: conflict.key,
        conflict_prefix: conflict.prefix,
        conflict_label: conflict.label,
        missing_dir_key,
        dir_label,
        outside_index_key,
        replaced_key,
        is_multi: !multi_items.is_empty(),
        multi_items,
    }
}

fn common_dir_prefix(items: &[MultiItemOutcome]) -> Option<String> {
    let mut seg_lists: Vec<Vec<String>> = Vec::new();
    let mut is_win = false;
    for item in items {
        if !item.matched {
            continue;
        }
        let from_opt = (!item.is_abstract_item).then_some(item.from.as_str());
        let paths = [from_opt, item.to.as_deref()];
        for path in paths.into_iter().flatten() {
            if has_windows_drive_prefix(path) {
                is_win = true;
            }
            if let Some(parent) = parent_dir_of(path, false) {
                seg_lists.push(
                    split_segments(&parent)
                        .into_iter()
                        .map(str::to_string)
                        .collect(),
                );
            }
        }
    }
    if seg_lists.is_empty() {
        return None;
    }
    let mut shared = seg_lists[0].clone();
    for segs in &seg_lists[1..] {
        let len = shared
            .iter()
            .zip(segs.iter())
            .take_while(|(a, b)| a == b)
            .count();
        shared.truncate(len);
    }
    if shared.is_empty() {
        return None;
    }
    if is_win {
        return Some(format!("{}\\", shared.join("\\")));
    }
    Some(format!("/{}/", shared.join("/")))
}

fn strip_prefix_display(path: &str, common_dir: Option<&str>) -> String {
    if let Some(prefix) = common_dir {
        if let Some(rest) = path.strip_prefix(prefix) {
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    display_basename(path)
}

pub(super) fn build_multi_preview(
    items: &[MultiItemOutcome],
    choice: Option<PathConflictChoice>,
    serial_mode: bool,
) -> MultiPreview {
    let common_dir = common_dir_prefix(items);
    let mut ordered: Vec<&MultiItemOutcome> = items.iter().collect();
    ordered.sort_by_key(|it| (!it.matched, it.source_idx));
    let rows = ordered
        .into_iter()
        .map(|it| {
            let from = if it.is_abstract_item {
                it.display_label.clone()
            } else {
                strip_prefix_display(&it.from, common_dir.as_deref())
            };
            let from_readonly = it.is_abstract_item;
            if !it.matched {
                return MultiPreviewRow {
                    source_idx: it.source_idx,
                    from,
                    to: "(対象外)".to_string(),
                    warn: false,
                    err: false,
                    dim: true,
                    same_path: false,
                    missing_from: it.missing_from,
                    from_readonly,
                    matched: false,
                    included: it.included,
                    has_conflict: false,
                };
            }
            let raw_to = it.to.as_deref().unwrap_or("");
            let use_rename = !serial_mode
                && it.included
                && it.conflict.is_some()
                && choice == Some(PathConflictChoice::Rename);
            let effective_to = if serial_mode && it.included {
                it.serial_to.as_deref().unwrap_or(raw_to)
            } else if use_rename {
                it.rename_to.as_deref().unwrap_or(raw_to)
            } else {
                raw_to
            };
            let same_path = !it.is_abstract_item
                && normalize_path(effective_to) == normalize_path(&it.from);
            let short_to =
                strip_prefix_display(effective_to, common_dir.as_deref());
            let has_conflict =
                it.conflict.is_some() && it.included && !serial_mode;
            if !it.included {
                return MultiPreviewRow {
                    source_idx: it.source_idx,
                    from,
                    to: short_to,
                    warn: false,
                    err: false,
                    dim: true,
                    same_path,
                    missing_from: it.missing_from,
                    from_readonly,
                    matched: true,
                    included: false,
                    has_conflict: false,
                };
            }
            if it.missing_from {
                return MultiPreviewRow {
                    source_idx: it.source_idx,
                    from,
                    to: short_to,
                    warn: false,
                    err: true,
                    dim: false,
                    same_path,
                    missing_from: true,
                    from_readonly,
                    matched: true,
                    included: true,
                    has_conflict,
                };
            }
            if serial_mode {
                return MultiPreviewRow {
                    source_idx: it.source_idx,
                    from,
                    to: short_to,
                    warn: false,
                    err: false,
                    dim: false,
                    same_path,
                    missing_from: false,
                    from_readonly,
                    matched: true,
                    included: true,
                    has_conflict: false,
                };
            }
            let Some(kind) = it.conflict else {
                return MultiPreviewRow {
                    source_idx: it.source_idx,
                    from,
                    to: short_to,
                    warn: false,
                    err: false,
                    dim: false,
                    same_path,
                    missing_from: false,
                    from_readonly,
                    matched: true,
                    included: true,
                    has_conflict: false,
                };
            };
            match choice {
                Some(PathConflictChoice::Rename) => MultiPreviewRow {
                    source_idx: it.source_idx,
                    from,
                    to: short_to,
                    warn: false,
                    err: false,
                    dim: false,
                    same_path,
                    missing_from: false,
                    from_readonly,
                    matched: true,
                    included: true,
                    has_conflict: true,
                },
                Some(PathConflictChoice::Overwrite) if kind.can_overwrite() => {
                    MultiPreviewRow {
                        source_idx: it.source_idx,
                        from,
                        to: short_to,
                        warn: false,
                        err: false,
                        dim: false,
                        same_path,
                        missing_from: false,
                        from_readonly,
                        matched: true,
                        included: true,
                        has_conflict: true,
                    }
                }
                Some(PathConflictChoice::Skip) => MultiPreviewRow {
                    source_idx: it.source_idx,
                    from,
                    to: short_to,
                    warn: false,
                    err: false,
                    dim: true,
                    same_path,
                    missing_from: false,
                    from_readonly,
                    matched: true,
                    included: true,
                    has_conflict: true,
                },
                _ => MultiPreviewRow {
                    source_idx: it.source_idx,
                    from,
                    to: short_to,
                    warn: true,
                    err: false,
                    dim: false,
                    same_path,
                    missing_from: false,
                    from_readonly,
                    matched: true,
                    included: true,
                    has_conflict: true,
                },
            }
        })
        .collect();
    MultiPreview { common_dir, rows }
}

const MULTI_FULL_RENDER_LIMIT: usize = 300;
const MULTI_SUMMARY_SAMPLE_COUNT: usize = 2;
const MULTI_SUMMARY_ISSUE_FULL_MAX: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MultiDisplayEntry {
    Row(usize),
    Ellipsis(String),
}

pub(super) fn plan_multi_display_rows(
    rows: &[MultiPreviewRow],
    issue_rep_idx: usize,
) -> Vec<MultiDisplayEntry> {
    if rows.len() <= MULTI_FULL_RENDER_LIMIT {
        return (0..rows.len()).map(MultiDisplayEntry::Row).collect();
    }
    let mut normal = Vec::new();
    let mut issues = Vec::new();
    for (idx, r) in rows.iter().enumerate() {
        if r.err || r.warn || r.has_conflict {
            issues.push(idx);
        } else {
            normal.push(idx);
        }
    }
    let mut out = Vec::new();
    let shown_normal = normal.len().min(MULTI_SUMMARY_SAMPLE_COUNT);
    for &idx in &normal[..shown_normal] {
        out.push(MultiDisplayEntry::Row(idx));
    }
    if normal.len() > shown_normal {
        let rest = normal.len() - shown_normal;
        out.push(MultiDisplayEntry::Ellipsis(format!("...（他 {rest} 件）")));
    }
    if issues.len() <= MULTI_SUMMARY_ISSUE_FULL_MAX {
        for idx in issues {
            out.push(MultiDisplayEntry::Row(idx));
        }
    } else {
        let rep = issues[issue_rep_idx % issues.len()];
        out.push(MultiDisplayEntry::Row(rep));
        let rest = issues.len() - 1;
        out.push(MultiDisplayEntry::Ellipsis(format!(
            "...（他 {rest} 件の警告/エラー）"
        )));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JumpCategory {
    FromError,
    ExtraError,
    Conflict,
    MissingDir,
    OutsideIndex,
    Replaced,
}

pub(super) fn jump_target_source_indices(
    cat: JumpCategory,
    state: &PreflightState,
    env: &dyn PathEnv,
) -> Vec<usize> {
    if !state.is_multi {
        return Vec::new();
    }
    let mounts = env.drv_candidates();
    match cat {
        JumpCategory::FromError => {
            let missing: Vec<usize> = state
                .multi_items
                .iter()
                .filter(|it| it.is_active() && it.missing_from)
                .map(|it| it.source_idx)
                .collect();
            if !missing.is_empty() {
                return missing;
            }
            state
                .multi_items
                .iter()
                .filter(|it| !it.matched)
                .map(|it| it.source_idx)
                .collect()
        }
        JumpCategory::ExtraError => state
            .multi_items
            .iter()
            .filter(|it| it.is_active())
            .filter(|it| {
                let Some(to) = it.to.as_deref() else {
                    return true;
                };
                if to.trim().is_empty() {
                    return true;
                }
                let parts = split_path_with_mounts(to, false, &mounts);
                validate_file_parts_multi(&parts, EditSide::To).is_some()
                    || !drv_exists(&parts, env)
            })
            .map(|it| it.source_idx)
            .collect(),
        JumpCategory::Conflict => state
            .multi_items
            .iter()
            .filter(|it| it.is_active() && it.conflict.is_some())
            .map(|it| it.source_idx)
            .collect(),
        JumpCategory::MissingDir => state
            .multi_items
            .iter()
            .filter(|it| it.is_active())
            .filter(|it| {
                it.to
                    .as_deref()
                    .and_then(|p| parent_dir_of(p, false))
                    .is_some_and(|d| !env.has_dir(&d))
            })
            .map(|it| it.source_idx)
            .collect(),
        JumpCategory::OutsideIndex => state
            .multi_items
            .iter()
            .filter(|it| it.is_active())
            .filter(|it| {
                it.to
                    .as_deref()
                    .and_then(|p| parent_dir_of(p, false))
                    .is_some_and(|d| env.is_outside_index(&d))
            })
            .map(|it| it.source_idx)
            .collect(),
        JumpCategory::Replaced => state
            .multi_items
            .iter()
            .filter(|it| it.is_active() && env.is_replaced(&it.from))
            .map(|it| it.source_idx)
            .collect(),
    }
}

pub(super) fn next_jump_index(
    prev: Option<(JumpCategory, usize)>,
    cat: JumpCategory,
    len: usize,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match prev {
        Some((prev_cat, idx)) if prev_cat == cat => Some((idx + 1) % len),
        _ => Some(0),
    }
}

pub(super) fn format_multi_tooltip(paths: &[&str], max_lines: usize) -> String {
    if paths.len() <= max_lines {
        return paths.join("\n");
    }
    let rest = paths.len() - max_lines;
    format!("{}\n...（他 {rest} 件）", paths[..max_lines].join("\n"))
}

pub(super) fn multi_to_card_display(
    items: &[MultiItemOutcome],
    conflict_choice: Option<PathConflictChoice>,
    serial_mode: bool,
    fallback_raw: &str,
) -> (String, String) {
    let targets: Vec<&str> = items
        .iter()
        .filter(|it| it.is_active())
        .filter_map(|it| {
            if serial_mode {
                it.serial_to.as_deref().or(it.to.as_deref())
            } else if conflict_choice == Some(PathConflictChoice::Rename)
                && it.conflict.is_some()
            {
                it.rename_to.as_deref().or(it.to.as_deref())
            } else {
                it.to.as_deref()
            }
        })
        .collect();
    if targets.is_empty() {
        return (display_basename(fallback_raw), fallback_raw.to_string());
    }
    (
        display_basename(targets[0]),
        format_multi_tooltip(&targets, 20),
    )
}

pub(super) const CARD_MIN_WIDTH: i32 = 560;
const CARD_AUTO_MAX_WIDTH: i32 = 720;
const CARD_AUTO_GROW_THRESHOLD: usize = 48;

pub(super) fn compute_auto_card_width(max_display_chars: usize) -> i32 {
    if max_display_chars <= CARD_AUTO_GROW_THRESHOLD {
        return CARD_MIN_WIDTH;
    }
    let extra = (max_display_chars - CARD_AUTO_GROW_THRESHOLD) as i32 * 7;
    (CARD_MIN_WIDTH + extra).min(CARD_AUTO_MAX_WIDTH)
}

pub(super) fn compute_resized_card_width(
    start_width: i32,
    delta_x: f64,
    is_right_edge: bool,
    container_width: i32,
) -> i32 {
    let max_w = (container_width - 48).max(CARD_MIN_WIDTH);
    let signed = if is_right_edge { delta_x } else { -delta_x };
    let target = (start_width as f64 + 2.0 * signed).round() as i32;
    target.clamp(CARD_MIN_WIDTH, max_w)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_path_card_plan(
    op: OpKind,
    sources: &[PathSourceItem],
    to_raw: &str,
    state: &PreflightState,
    consent: &ConsentState,
    serial_mode: bool,
    inherit_tags: bool,
    refresh_replaced_paths: Vec<PathBuf>,
) -> Option<PathCardPlan> {
    if !consent.can_execute(state) || sources.is_empty() {
        return None;
    }
    let choice = consent.conflict_choice;
    let items = if !state.is_multi {
        let src = &sources[0];
        if op == OpKind::Copy && src.is_abstract_item {
            return None;
        }
        let overwrite = state.conflict_kind == Some(TargetConflict::Exists)
            && choice == Some(PathConflictChoice::Overwrite);
        vec![PlannedPathOp {
            item_id: src.item_id,
            from: PathBuf::from(&src.from_path),
            to: PathBuf::from(to_raw.trim()),
            is_itemfile: src.is_itemfile,
            is_hardlink_entry: src.is_hardlink_entry,
            is_abstract_item: src.is_abstract_item,
            skip: false,
            overwrite,
        }]
    } else {
        let mut out = Vec::with_capacity(state.multi_items.len());
        for it in &state.multi_items {
            if !it.is_active() {
                continue;
            }
            let Some(src) = sources.get(it.source_idx) else {
                continue;
            };
            if op == OpKind::Copy && src.is_abstract_item {
                continue;
            }
            let Some(raw_to) = it.to.as_deref() else {
                continue;
            };
            let has_conflict = it.conflict.is_some() && !serial_mode;
            if has_conflict && choice == Some(PathConflictChoice::Skip) {
                out.push(PlannedPathOp {
                    item_id: src.item_id,
                    from: PathBuf::from(&src.from_path),
                    to: PathBuf::from(raw_to),
                    is_itemfile: src.is_itemfile,
                    is_hardlink_entry: src.is_hardlink_entry,
                    is_abstract_item: src.is_abstract_item,
                    skip: true,
                    overwrite: false,
                });
                continue;
            }
            let effective_to = if serial_mode {
                it.serial_to.as_deref().unwrap_or(raw_to)
            } else if has_conflict && choice == Some(PathConflictChoice::Rename)
            {
                it.rename_to.as_deref().unwrap_or(raw_to)
            } else {
                raw_to
            };
            let overwrite = has_conflict
                && choice == Some(PathConflictChoice::Overwrite)
                && it.conflict.is_some_and(|k| k.can_overwrite());
            out.push(PlannedPathOp {
                item_id: src.item_id,
                from: PathBuf::from(&src.from_path),
                to: PathBuf::from(effective_to),
                is_itemfile: src.is_itemfile,
                is_hardlink_entry: src.is_hardlink_entry,
                is_abstract_item: src.is_abstract_item,
                skip: false,
                overwrite,
            });
        }
        out
    };
    Some(PathCardPlan {
        op,
        inherit_tags,
        allow_mkdir: state.missing_dir_key.is_some() && consent.mkdir_consented,
        allow_add_index: state.outside_index_key.is_some()
            && consent.outside_index_consented,
        refresh_replaced_paths,
        items,
    })
}
