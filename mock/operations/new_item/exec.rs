use ttfm::TypedTag;

use super::{
    branches_from_node, finalize_branch, merge_tag, CreateChoice,
    CreateExecPlan, CreationBranch, CreationMenuItem, ParsedTagOrType,
    TagOrTypeMode, PROVISIONAL_ITEM_NAME,
};
use crate::domain::rank_adjust::CREATED_ITEM_RANK;
use crate::domain::tags::{
    definable_tag, definable_type, escape_ttql_quoted, tag_text,
};
use crate::operations::templates::OsTemplate;

/// Collect inherited tags for Tag/Type definition creation (including `name:`).
pub fn def_inherited_tags(branch: &CreationBranch) -> Vec<TypedTag> {
    let mut out = branch.tags.clone();
    for tag in &branch.extra_def_tags {
        merge_tag(&mut out, tag.clone());
    }
    out
}

/// Parse a single-line Tag/Type definition input under `mode`.
pub fn parse_tag_or_type_input(
    raw: &str,
    mode: TagOrTypeMode,
) -> Result<ParsedTagOrType, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Type 名または Type:Label を入力してください");
    }
    match trimmed.split_once(':') {
        None => {
            if mode == TagOrTypeMode::TagOnly {
                return Err(
                    "このクエリでは Type:Label 形式でタグ定義を入力してください",
                );
            }
            definable_type(trimmed).map(ParsedTagOrType::Type)
        }
        Some((type_part, label_part)) if label_part.trim().is_empty() => {
            if mode == TagOrTypeMode::TagOnly {
                return Err(
                    "このクエリでは Type:Label 形式でタグ定義を入力してください",
                );
            }
            definable_type(type_part).map(ParsedTagOrType::Type)
        }
        Some(_) => {
            if mode == TagOrTypeMode::TypeOnly {
                return Err("このクエリでは Type 名のみ入力してください");
            }
            definable_tag(trimmed).map(ParsedTagOrType::Tag)
        }
    }
}

/// Filter existing Type names before `:` is entered in the Tag/Type dialog.
pub fn filter_create_type_candidates(
    all_types: &[String],
    raw_input: &str,
) -> Vec<String> {
    if raw_input.contains(':') {
        return Vec::new();
    }
    let needle = raw_input.trim().to_ascii_lowercase();
    let mut prefix_hits = Vec::new();
    let mut other_hits = Vec::new();
    for name in all_types {
        let lower = name.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if !needle.is_empty() && !lower.contains(&needle) {
            continue;
        }
        if prefix_hits.contains(&lower) || other_hits.contains(&lower) {
            continue;
        }
        if !needle.is_empty() && lower.starts_with(&needle) {
            prefix_hits.push(lower);
        } else {
            other_hits.push(lower);
        }
    }
    prefix_hits.sort();
    other_hits.sort();
    prefix_hits.extend(other_hits);
    prefix_hits
}

/// Determine whether Tag/Type creation allows tags, types, or both.
pub fn tag_or_type_mode_for(branches: &[CreationBranch]) -> TagOrTypeMode {
    let mut allow_tag = false;
    let mut allow_type = false;
    for branch in branches {
        if branch.uncreatable_reason.is_some() {
            continue;
        }
        allow_tag |= branch.allow_tag_def;
        allow_type |= branch.allow_type_def;
    }
    match (allow_tag, allow_type) {
        (true, false) => TagOrTypeMode::TagOnly,
        (false, true) => TagOrTypeMode::TypeOnly,
        _ => TagOrTypeMode::Either,
    }
}

/// Format the floating creation menu header label for `branches`.
pub fn creation_menu_header(branches: &[CreationBranch]) -> String {
    let Some(first) = branches.first() else {
        return "+新規作成".to_string();
    };
    let Some(dir) = first.parentdir.as_deref() else {
        return "+新規作成".to_string();
    };
    let all_same = branches.iter().all(|b| b.parentdir.as_deref() == Some(dir));
    if all_same {
        format!("+新規作成 ({})", dir.display())
    } else {
        "+新規作成".to_string()
    }
}

/// Return the unwritable directory reason when no creation items remain.
pub fn unwritable_file_notice(branches: &[CreationBranch]) -> Option<String> {
    if branches.iter().any(|b| b.uncreatable_reason.is_none()) {
        return None;
    }
    branches
        .iter()
        .find_map(|b| b.dir_unwritable_reason.clone())
}

/// Parse a committed TTQL query into per-OR-branch item creation plans.
pub fn plan_creation_branches(
    query: &str,
) -> Result<Vec<CreationBranch>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(vec![finalize_branch(CreationBranch::default())]);
    }
    let node = ttfm::query::parse_nowarn(trimmed)
        .map_err(|error| error.to_string())?;
    let mut branches: Vec<CreationBranch> = branches_from_node(&node)
        .into_iter()
        .map(finalize_branch)
        .collect();
    branches.dedup();
    Ok(branches)
}

fn template_matches_ext(tpl: &OsTemplate, ext_hint: Option<&str>) -> bool {
    let Some(ext) = ext_hint.map(|e| e.trim_start_matches('.')) else {
        return true;
    };
    if ext.is_empty() {
        return true;
    }
    tpl.path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Return true if `branch` accepts the requested `choice`.
pub fn branch_supports_choice(
    branch: &CreationBranch,
    choice: &CreateChoice,
) -> bool {
    if branch.uncreatable_reason.is_some() {
        return false;
    }
    match choice {
        CreateChoice::Item => branch.allow_item,
        CreateChoice::TextFile => branch.allow_text_file,
        CreateChoice::TagOrType => {
            branch.allow_tag_def || branch.allow_type_def
        }
        CreateChoice::Template(tpl) => {
            branch.allow_templates
                && template_matches_ext(tpl, branch.ext_hint.as_deref())
        }
    }
}

/// Build the blank-area right-click creation menu entries for `branches`.
pub fn creation_menu_items(
    branches: &[CreationBranch],
    templates: &[OsTemplate],
) -> Vec<CreationMenuItem> {
    let mut items = Vec::new();
    let builtins = [
        (CreateChoice::Item, "アイテム"),
        (CreateChoice::TextFile, "テキストファイル"),
        (CreateChoice::TagOrType, "タグ / タイプ"),
    ];
    for (choice, label) in builtins {
        if branches.iter().any(|b| branch_supports_choice(b, &choice)) {
            items.push(CreationMenuItem {
                label: label.to_string(),
                choice,
                is_template: false,
            });
        }
    }
    for tpl in templates {
        let choice = CreateChoice::Template(tpl.clone());
        if branches.iter().any(|b| branch_supports_choice(b, &choice)) {
            items.push(CreationMenuItem {
                label: tpl.display_name.clone(),
                choice,
                is_template: true,
            });
        }
    }
    items
}

fn format_name_tag(name: &str) -> String {
    let escaped = escape_ttql_quoted(name, false);
    format!("name:\"{escaped}\"")
}

fn join_edit_parts(parts: Vec<String>) -> Option<String> {
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Reject path separators and traversal components in new item/file names.
pub fn validate_creation_filename(name: &str) -> Result<(), &'static str> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.contains(['/', '\\']) || trimmed == "." || trimmed == ".." {
        return Err("名前にパス区切りや '..' は使用できません");
    }
    Ok(())
}

/// Build the TTFM command plan for creating an item/file from `branch`.
pub fn build_create_spec(
    branch: &CreationBranch,
    choice: &CreateChoice,
    name_input: &str,
) -> CreateExecPlan {
    let trimmed = name_input.trim();
    let effective_name = if trimmed.is_empty() {
        PROVISIONAL_ITEM_NAME
    } else {
        trimmed
    };
    let inherited: Vec<String> = branch.tags.iter().map(tag_text).collect();
    let default_rank =
        (!branch.has_rank).then(|| format!("rank:{CREATED_ITEM_RANK}"));

    match (choice, &branch.parentdir) {
        (CreateChoice::Template(tpl), Some(dir)) => {
            let escaped_tpl =
                escape_ttql_quoted(&tpl.path.to_string_lossy(), false);
            let mut parts = vec![format!("itemdata:::\"{escaped_tpl}\"")];
            parts.push(format_name_tag(effective_name));
            parts.extend(default_rank);
            parts.extend(inherited);
            CreateExecPlan::TemplateIntoDir {
                temp_edit: parts.join(" "),
                target_path: dir.join(effective_name),
            }
        }
        (CreateChoice::Template(tpl), None) => {
            let escaped_tpl =
                escape_ttql_quoted(&tpl.path.to_string_lossy(), false);
            let mut parts = vec![format!("itemdata:::\"{escaped_tpl}\"")];
            parts.push(format_name_tag(effective_name));
            parts.extend(default_rank);
            parts.extend(inherited);
            CreateExecPlan::Single {
                search: "new:::".into(),
                edit: join_edit_parts(parts),
            }
        }
        (CreateChoice::TextFile, Some(dir)) => {
            let target = dir.join(effective_name);
            let escaped = escape_ttql_quoted(&target.to_string_lossy(), false);
            let mut parts = Vec::new();
            parts.extend(default_rank);
            parts.extend(inherited);
            CreateExecPlan::Single {
                search: format!("new::\"{escaped}\""),
                edit: join_edit_parts(parts),
            }
        }
        (CreateChoice::TextFile, None) => {
            let mut parts = vec![format_name_tag(effective_name)];
            parts.extend(default_rank);
            parts.extend(inherited);
            CreateExecPlan::Single {
                search: "new:::".into(),
                edit: join_edit_parts(parts),
            }
        }
        (CreateChoice::Item | CreateChoice::TagOrType, _) => {
            let mut parts = vec![format_name_tag(effective_name)];
            parts.extend(default_rank);
            parts.extend(inherited);
            CreateExecPlan::Single {
                search: "new::".into(),
                edit: join_edit_parts(parts),
            }
        }
    }
}

/// Return the default filename prefill for the creation name dialog.
pub fn default_name_for_choice(
    branch: &CreationBranch,
    choice: &CreateChoice,
) -> String {
    match choice {
        CreateChoice::Template(tpl) => tpl.filename.clone(),
        CreateChoice::Item
        | CreateChoice::TextFile
        | CreateChoice::TagOrType => {
            branch.default_name.clone().unwrap_or_default()
        }
    }
}
