use std::path::PathBuf;

use ttfm::query::{BasicOp, ComparisonOp, Operand};
use ttfm::types::SType;
use ttfm::{QueryNode, TagType, TypedTag};

use super::rank_adjust::CREATED_ITEM_RANK;
use super::tags::{escape_ttql_quoted, is_editable, tag_text};
use super::templates::OsTemplate;

pub const PROVISIONAL_ITEM_NAME: &str = "_new_ttfm_item";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreateChoice {
    Item,
    TextFile,
    Template(OsTemplate),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CreationBranch {
    pub label: String,
    pub parentdir: Option<PathBuf>,
    pub has_itemdata: bool,
    pub has_itemfile_type: bool,
    pub has_rank: bool,
    pub default_name: Option<String>,
    pub tags: Vec<TypedTag>,
    pub uncreatable_reason: Option<String>,
    stem_hint: Option<String>,
    ext_hint: Option<String>,
    parentdir_conflict: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationMenuItem {
    pub label: String,
    pub choice: CreateChoice,
    pub is_template: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreateExecPlan {
    Single {
        search: String,
        edit: Option<String>,
    },
    TemplateIntoDir {
        temp_edit: String,
        target_path: PathBuf,
    },
}

fn has_glob_meta(raw: &str) -> bool {
    raw.contains(['*', '?', '['])
}

fn reject(branch: &mut CreationBranch, reason: impl Into<String>) {
    if branch.uncreatable_reason.is_none() {
        branch.uncreatable_reason = Some(reason.into());
    }
}

fn merge_tag(target: &mut Vec<TypedTag>, tag: TypedTag) {
    if !target.contains(&tag) {
        target.push(tag);
    }
}

fn apply_tag_constraint(branch: &mut CreationBranch, tag: TypedTag) {
    let ty = tag.tag_type();
    let val = tag.as_str();
    match ty {
        TagType::Base(SType::TypedTag | SType::Type) => {
            reject(branch, "定義クエリからは新規作成できません");
        }
        TagType::Base(SType::Parentdir) => {
            if has_glob_meta(&val) {
                reject(
                    branch,
                    "ワイルドカードを含む parentdir には作成できません",
                );
                return;
            }
            let path = PathBuf::from(&val);
            if !path.is_absolute() {
                reject(branch, "絶対パスの parentdir のみ作成できます");
                return;
            }
            match &branch.parentdir {
                Some(existing) if *existing != path => {
                    branch.parentdir_conflict = true;
                    reject(
                        branch,
                        "複数の異なる parentdir 条件が指定されています",
                    );
                }
                _ => branch.parentdir = Some(path),
            }
        }
        TagType::Base(SType::Itemdata) => {
            branch.has_itemdata = true;
        }
        TagType::Base(SType::ItemfileType) => {
            branch.has_itemfile_type = true;
        }
        TagType::Base(SType::Rank) => {
            branch.has_rank = true;
            if !has_glob_meta(&val) && !val.is_empty() {
                merge_tag(&mut branch.tags, tag);
            }
        }
        TagType::Base(SType::Filename) => {
            if !has_glob_meta(&val) && !val.is_empty() {
                branch.default_name = Some(val);
            }
        }
        TagType::Base(SType::Name) => {
            if !has_glob_meta(&val)
                && !val.is_empty()
                && branch.default_name.is_none()
            {
                branch.default_name = Some(val);
            }
        }
        TagType::Base(SType::Stem) => {
            if !has_glob_meta(&val) && !val.is_empty() {
                branch.stem_hint = Some(val);
            }
        }
        TagType::Base(SType::Extension) => {
            if !has_glob_meta(&val) && !val.is_empty() {
                branch.ext_hint = Some(val);
            }
        }
        TagType::Base(SType::Path) => {}
        _ => {
            if is_editable(&ty) && !has_glob_meta(&val) {
                merge_tag(&mut branch.tags, tag);
            }
        }
    }
}

fn merge_branch(
    left: &CreationBranch,
    right: &CreationBranch,
) -> CreationBranch {
    let mut out = left.clone();
    if out.uncreatable_reason.is_none() {
        out.uncreatable_reason = right.uncreatable_reason.clone();
    }
    if out.parentdir_conflict || right.parentdir_conflict {
        out.parentdir_conflict = true;
    }
    match (&out.parentdir, &right.parentdir) {
        (None, Some(path)) => out.parentdir = Some(path.clone()),
        (Some(a), Some(b)) if a != b => {
            out.parentdir_conflict = true;
            reject(&mut out, "複数の異なる parentdir 条件が指定されています");
        }
        _ => {}
    }
    out.has_itemdata |= right.has_itemdata;
    out.has_itemfile_type |= right.has_itemfile_type;
    out.has_rank |= right.has_rank;
    if out.default_name.is_none() {
        out.default_name = right.default_name.clone();
    }
    if out.stem_hint.is_none() {
        out.stem_hint = right.stem_hint.clone();
    }
    if out.ext_hint.is_none() {
        out.ext_hint = right.ext_hint.clone();
    }
    for tag in &right.tags {
        merge_tag(&mut out.tags, tag.clone());
    }
    out
}

fn is_wildcard_star_node(node: &QueryNode) -> bool {
    match node {
        QueryNode::TypedTag(tag) => {
            tag.tag_type().as_str() == "*" && tag.as_str() == "*"
        }
        _ => false,
    }
}

fn branches_from_node(node: &QueryNode) -> Vec<CreationBranch> {
    if is_wildcard_star_node(node) {
        return vec![CreationBranch::default()];
    }
    match node {
        QueryNode::TypedTag(tag) => {
            let mut branch = CreationBranch::default();
            apply_tag_constraint(&mut branch, tag.clone());
            vec![branch]
        }
        QueryNode::ColumnMatch { tag, label } => {
            let mut branch = CreationBranch::default();
            apply_tag_constraint(&mut branch, TypedTag::retag(*tag, label));
            vec![branch]
        }
        QueryNode::Or(children) => {
            children.iter().flat_map(branches_from_node).collect()
        }
        QueryNode::And(children) => {
            children
                .iter()
                .fold(vec![CreationBranch::default()], |acc, c| {
                    let next = branches_from_node(c);
                    let mut product = Vec::new();
                    for a in &acc {
                        for b in &next {
                            product.push(merge_branch(a, b));
                        }
                    }
                    product
                })
        }
        QueryNode::Difference(left, _) => branches_from_node(left),
        QueryNode::Comparison(cmp) => {
            let mut branch = CreationBranch::default();
            if let Operand::TypeRef(tag_type) = &cmp.first {
                if let [(
                    ComparisonOp::Scalar(BasicOp::Eq)
                    | ComparisonOp::Label(BasicOp::Eq),
                    Operand::Literal(label),
                )] = cmp.rest.as_slice()
                {
                    let tag = TypedTag::new(tag_type.clone(), label.as_str());
                    apply_tag_constraint(&mut branch, tag);
                }
            }
            vec![branch]
        }
        QueryNode::Aggregation(_) | QueryNode::Nest(_) | QueryNode::Eval(_) => {
            let mut branch = CreationBranch::default();
            reject(&mut branch, "集約・ネスト・動的クエリからは作成できません");
            vec![branch]
        }
        QueryNode::ChainedComparison(_)
        | QueryNode::OriginRef(_)
        | QueryNode::DateTimeRange { .. } => vec![CreationBranch::default()],
    }
}

fn finalize_branch(mut branch: CreationBranch) -> CreationBranch {
    if branch.parentdir.is_some()
        && (branch.has_itemdata || branch.has_itemfile_type)
    {
        reject(
            &mut branch,
            "parentdir と itemdata / itemfile_type は併用できません",
        );
    }
    if branch.default_name.is_none() {
        branch.default_name = match (&branch.stem_hint, &branch.ext_hint) {
            (Some(stem), Some(ext)) => {
                Some(format!("{stem}.{}", ext.trim_start_matches('.')))
            }
            (Some(stem), None) => Some(stem.clone()),
            _ => None,
        };
    }
    let mut parts = Vec::new();
    if let Some(dir) = &branch.parentdir {
        parts.push(dir.display().to_string());
    }
    for tag in &branch.tags {
        parts.push(tag.to_string());
    }
    branch.label = if parts.is_empty() {
        "既定".to_string()
    } else {
        parts.join(" & ")
    };
    branch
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

/// Return true if `branch` accepts the requested `choice`.
pub fn branch_supports_choice(
    branch: &CreationBranch,
    choice: &CreateChoice,
) -> bool {
    if branch.uncreatable_reason.is_some() {
        return false;
    }
    match choice {
        CreateChoice::Item => {
            branch.parentdir.is_none()
                && !branch.has_itemdata
                && !branch.has_itemfile_type
        }
        CreateChoice::TextFile => true,
        CreateChoice::Template(_) => !branch.has_itemdata,
    }
}

/// Build the blank-area right-click creation menu entries for `branches`.
pub fn creation_menu_items(
    branches: &[CreationBranch],
    templates: &[OsTemplate],
) -> Vec<CreationMenuItem> {
    let creatable: Vec<&CreationBranch> = branches
        .iter()
        .filter(|b| b.uncreatable_reason.is_none())
        .collect();
    if creatable.is_empty() {
        return Vec::new();
    }
    let all_parentdir = creatable.iter().all(|b| b.parentdir.is_some());
    let any_itemfile_mode = creatable.iter().any(|b| {
        b.parentdir.is_none() && (b.has_itemdata || b.has_itemfile_type)
    });
    let allow_templates = creatable.iter().any(|b| !b.has_itemdata);
    let mut items = Vec::new();

    if all_parentdir {
        let dir_label = if creatable.len() == 1 {
            creatable[0]
                .parentdir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "選択先".into())
        } else {
            "選択先".into()
        };
        items.push(CreationMenuItem {
            label: format!("新規テキストファイル ({dir_label})"),
            choice: CreateChoice::TextFile,
            is_template: false,
        });
    } else if any_itemfile_mode {
        items.push(CreationMenuItem {
            label: "新規テキストファイル".into(),
            choice: CreateChoice::TextFile,
            is_template: false,
        });
    } else {
        items.push(CreationMenuItem {
            label: "新規アイテム".into(),
            choice: CreateChoice::Item,
            is_template: false,
        });
        items.push(CreationMenuItem {
            label: "新規テキストファイル".into(),
            choice: CreateChoice::TextFile,
            is_template: false,
        });
    }

    if allow_templates {
        for tpl in templates {
            items.push(CreationMenuItem {
                label: tpl.display_name.clone(),
                choice: CreateChoice::Template(tpl.clone()),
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
        (CreateChoice::Item, _) => {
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
        CreateChoice::Item | CreateChoice::TextFile => {
            branch.default_name.clone().unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tpl() -> OsTemplate {
        OsTemplate {
            display_name: "My Note.md".into(),
            filename: "My Note.md".into(),
            path: PathBuf::from("/tmp/tpl/My \"Note\".md"),
        }
    }

    #[test]
    fn plan_creation_branches_handles_or_parentdir_tags_and_hints() {
        let q = "parentdir:\"/tmp/a\" & stem:report & extension:md & \
                 project:alpha | parentdir:\"/tmp/b\" & mood:calm";
        let branches = plan_creation_branches(q).unwrap();
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[0].parentdir, Some(PathBuf::from("/tmp/a")));
        assert_eq!(branches[0].default_name.as_deref(), Some("report.md"));
        assert_eq!(branches[0].tags, vec![TypedTag::new("project", "alpha")]);
        assert!(branches[0].uncreatable_reason.is_none());

        assert_eq!(branches[1].parentdir, Some(PathBuf::from("/tmp/b")));
        assert_eq!(branches[1].tags, vec![TypedTag::new("mood", "calm")]);
    }

    #[test]
    fn plan_creation_branches_rejects_conflicting_and_meta_queries() {
        let conflict = plan_creation_branches(
            "parentdir:\"/tmp/a\" & parentdir:\"/tmp/b\"",
        )
        .unwrap();
        assert!(conflict[0].uncreatable_reason.is_some());

        let combo =
            plan_creation_branches("parentdir:\"/tmp/a\" & itemfile_type:text")
                .unwrap();
        assert!(combo[0].uncreatable_reason.is_some());

        let agg = plan_creation_branches("count(project:a)").unwrap();
        assert!(agg[0].uncreatable_reason.is_some());

        let wildcard = plan_creation_branches("parentdir:\"/tmp/*\"").unwrap();
        assert!(wildcard[0].uncreatable_reason.is_some());
    }

    #[test]
    fn build_create_spec_escapes_quotes_and_uses_provisional_name_for_blank() {
        let mut branch = CreationBranch::default();
        branch.tags.push(TypedTag::new("project", "alpha"));
        let item_plan = build_create_spec(&branch, &CreateChoice::Item, "   ");
        assert_eq!(
            item_plan,
            CreateExecPlan::Single {
                search: "new::".into(),
                edit: Some(format!(
                    "name:\"{PROVISIONAL_ITEM_NAME}\" rank:1 project:alpha"
                )),
            }
        );

        let dir_branch = CreationBranch {
            parentdir: Some(PathBuf::from("/tmp/my dir")),
            tags: vec![TypedTag::new("project", "beta")],
            ..Default::default()
        };
        let tpl = sample_tpl();
        let moved = build_create_spec(
            &dir_branch,
            &CreateChoice::Template(tpl),
            "out \"1\".md",
        );
        match moved {
            CreateExecPlan::TemplateIntoDir {
                temp_edit,
                target_path,
            } => {
                assert!(temp_edit
                    .contains("itemdata:::\"/tmp/tpl/My \\\"Note\\\".md\""));
                assert!(temp_edit.contains("name:\"out \\\"1\\\".md\""));
                assert!(temp_edit.contains("project:beta"));
                assert_eq!(
                    target_path,
                    PathBuf::from("/tmp/my dir/out \"1\".md")
                );
            }
            other => panic!("expected TemplateIntoDir, got {other:?}"),
        }
    }

    #[test]
    fn itemfile_type_without_parentdir_omits_new_item_option() {
        let branches = plan_creation_branches("itemfile_type:gztext").unwrap();
        let menu = creation_menu_items(&branches, &[sample_tpl()]);
        let labels: Vec<&str> = menu.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["新規テキストファイル", "My Note.md"]);
    }

    #[test]
    fn itemdata_without_parentdir_omits_templates() {
        let branches = plan_creation_branches("itemdata:hello").unwrap();
        let menu = creation_menu_items(&branches, &[sample_tpl()]);
        let labels: Vec<&str> = menu.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["新規テキストファイル"]);
    }
}
