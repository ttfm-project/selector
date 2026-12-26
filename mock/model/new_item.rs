use std::path::{Path, PathBuf};

use relm4::gtk::gio;
use relm4::gtk::prelude::FileExt;
use ttfm::query::{BasicOp, ComparisonOp, Operand};
use ttfm::types::SType;
use ttfm::{QueryNode, TagType, TypedTag};

use super::rank_adjust::CREATED_ITEM_RANK;
use super::tags::{
    definable_tag, definable_type, escape_ttql_quoted, is_editable, tag_text,
};
use super::templates::OsTemplate;

pub const PROVISIONAL_ITEM_NAME: &str = "_new_ttfm_item";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreateChoice {
    Item,
    TextFile,
    TagOrType,
    Template(OsTemplate),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagOrTypeMode {
    Either,
    TagOnly,
    TypeOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParsedTagOrType {
    Type(TagType),
    Tag(TypedTag),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreationBranch {
    pub label: String,
    pub parentdir: Option<PathBuf>,
    pub has_itemdata: bool,
    pub has_itemfile_type: bool,
    pub has_rank: bool,
    pub default_name: Option<String>,
    pub tags: Vec<TypedTag>,
    pub extra_def_tags: Vec<TypedTag>,
    pub uncreatable_reason: Option<String>,
    pub dir_unwritable_reason: Option<String>,
    pub allow_item: bool,
    pub allow_text_file: bool,
    pub allow_templates: bool,
    pub allow_tag_def: bool,
    pub allow_type_def: bool,
    stem_hint: Option<String>,
    ext_hint: Option<String>,
    parentdir_conflict: bool,
}

impl Default for CreationBranch {
    fn default() -> Self {
        Self {
            label: String::new(),
            parentdir: None,
            has_itemdata: false,
            has_itemfile_type: false,
            has_rank: false,
            default_name: None,
            tags: Vec::new(),
            extra_def_tags: Vec::new(),
            uncreatable_reason: None,
            dir_unwritable_reason: None,
            allow_item: true,
            allow_text_file: true,
            allow_templates: true,
            allow_tag_def: true,
            allow_type_def: true,
            stem_hint: None,
            ext_hint: None,
            parentdir_conflict: false,
        }
    }
}

impl CreationBranch {
    fn set_file_only(&mut self) {
        self.allow_item = false;
        self.allow_tag_def = false;
        self.allow_type_def = false;
    }

    fn set_item_only(&mut self) {
        self.allow_text_file = false;
        self.allow_templates = false;
        self.allow_tag_def = false;
        self.allow_type_def = false;
    }

    fn set_tag_def_only(&mut self) {
        self.allow_item = false;
        self.allow_text_file = false;
        self.allow_templates = false;
        self.allow_type_def = false;
    }

    fn set_type_def_only(&mut self) {
        self.allow_item = false;
        self.allow_text_file = false;
        self.allow_templates = false;
        self.allow_tag_def = false;
    }

    fn any_allowed(&self) -> bool {
        self.allow_item
            || self.allow_text_file
            || self.allow_templates
            || self.allow_tag_def
            || self.allow_type_def
    }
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

fn apply_parentdir_path(branch: &mut CreationBranch, path: PathBuf) {
    match &branch.parentdir {
        Some(existing) if *existing != path => {
            branch.parentdir_conflict = true;
            reject(branch, "複数の異なる parentdir 条件が指定されています");
        }
        _ => branch.parentdir = Some(path),
    }
}

fn apply_tag_constraint(branch: &mut CreationBranch, tag: TypedTag) {
    let ty = tag.tag_type();
    let val = tag.as_str();
    match ty {
        TagType::Base(SType::TypedTag) => {
            branch.set_tag_def_only();
            if val != "*" && !has_glob_meta(&val) && !val.is_empty() {
                match definable_tag(&val) {
                    Ok(def) => branch.default_name = Some(def.to_string()),
                    Err(_) => {
                        reject(branch, "このタグ定義は新規作成できません");
                    }
                }
            }
        }
        TagType::Base(SType::Type) => {
            branch.set_type_def_only();
            if val != "*" && !has_glob_meta(&val) && !val.is_empty() {
                match definable_type(&val) {
                    Ok(def) => branch.default_name = Some(def.to_string()),
                    Err(_) => {
                        reject(branch, "組み込みの Type は作成できません");
                    }
                }
            }
        }
        TagType::Base(SType::ItemKind) => {
            match val.trim().to_ascii_lowercase().as_str() {
                "item" => branch.set_item_only(),
                "file" => branch.set_file_only(),
                "tag" => branch.set_tag_def_only(),
                "type" => branch.set_type_def_only(),
                _ => {
                    reject(branch, "この item_kind からは新規作成できません");
                }
            }
        }
        TagType::Base(SType::IsDir) => {
            match val.trim().to_ascii_lowercase().as_str() {
                "true" => reject(branch, "ディレクトリは新規作成できません"),
                "false" => branch.set_file_only(),
                _ => reject(branch, "この is_dir 条件からは作成できません"),
            }
        }
        TagType::Base(SType::Origin) => {
            match val.trim().to_ascii_lowercase().as_str() {
                "file" => branch.set_file_only(),
                "user" => {}
                "builtin" | "plugin" => reject(
                    branch,
                    "組み込み・プラグインのアイテムは新規作成できません",
                ),
                _ => reject(branch, "この origin 条件からは作成できません"),
            }
        }
        TagType::Base(
            SType::ItemId
            | SType::Size
            | SType::Hash
            | SType::Filelink
            | SType::Definition,
        ) => {
            reject(branch, "この条件からは新規作成できません");
        }
        TagType::Base(SType::Parentdir) => {
            branch.set_file_only();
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
            apply_parentdir_path(branch, path);
        }
        TagType::Base(SType::Path) => {
            branch.set_file_only();
            let path = PathBuf::from(&val);
            if has_glob_meta(&val) || !path.is_absolute() {
                reject(branch, "この path 条件からは新規作成できません");
                return;
            }
            let Some(parent) = path.parent() else {
                reject(branch, "この path 条件からは新規作成できません");
                return;
            };
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                reject(branch, "この path 条件からは新規作成できません");
                return;
            };
            apply_parentdir_path(branch, parent.to_path_buf());
            branch.default_name = Some(name.to_string());
        }
        TagType::Base(SType::Itemdata) => {
            branch.has_itemdata = true;
            branch.set_file_only();
            branch.allow_templates = false;
        }
        TagType::Base(SType::Itemfile | SType::ItemfileType) => {
            branch.has_itemfile_type = true;
            branch.set_file_only();
        }
        TagType::Base(SType::Mtime) => {
            branch.set_file_only();
        }
        TagType::Base(SType::Rank) => {
            branch.has_rank = true;
            if !has_glob_meta(&val) && !val.is_empty() {
                merge_tag(&mut branch.tags, tag);
            }
        }
        TagType::Base(SType::Filename) => {
            branch.set_file_only();
            if !has_glob_meta(&val) && !val.is_empty() {
                branch.default_name = Some(val);
            }
        }
        TagType::Base(SType::Name) => {
            if !has_glob_meta(&val) && !val.is_empty() {
                if branch.default_name.is_none() {
                    branch.default_name = Some(val);
                }
                merge_tag(&mut branch.extra_def_tags, tag);
            }
        }
        TagType::Base(SType::Stem) => {
            branch.set_file_only();
            if !has_glob_meta(&val) && !val.is_empty() {
                branch.stem_hint = Some(val);
            }
        }
        TagType::Base(SType::Extension) => {
            branch.set_file_only();
            if !has_glob_meta(&val) && !val.is_empty() {
                branch.ext_hint = Some(val);
            }
        }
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
    if out.dir_unwritable_reason.is_none() {
        out.dir_unwritable_reason = right.dir_unwritable_reason.clone();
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
    out.allow_item &= right.allow_item;
    out.allow_text_file &= right.allow_text_file;
    out.allow_templates &= right.allow_templates;
    out.allow_tag_def &= right.allow_tag_def;
    out.allow_type_def &= right.allow_type_def;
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
    for tag in &right.extra_def_tags {
        merge_tag(&mut out.extra_def_tags, tag.clone());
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
    if !branch.any_allowed() {
        reject(
            &mut branch,
            "現在のクエリ条件を満たすアイテムは作成できません",
        );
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

/// Check whether `dir` exists and is writable by the effective user.
pub fn check_dir_writable(dir: &Path) -> Result<(), &'static str> {
    if !dir.is_dir() {
        return Err("ディレクトリが存在しません");
    }
    let info = gio::File::for_path(dir).query_info(
        "access::can-write",
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    );
    let Ok(info) = info else {
        return Err("書き込み権限を確認できません");
    };
    if info.has_attribute("access::can-write") {
        if info.boolean("access::can-write") {
            return Ok(());
        }
        return Err("書き込み権限がありません");
    }
    // Fallback when filesystem does not expose access::can-write attribute.
    let Ok(meta) = std::fs::metadata(dir) else {
        return Err("書き込み権限を確認できません");
    };
    if meta.permissions().readonly() {
        return Err("書き込み権限がありません");
    }
    Ok(())
}

/// Validate directory writability on every creatable branch with `parentdir`.
pub fn validate_branch_dirs(
    branches: &mut [CreationBranch],
    check_dir: impl Fn(&Path) -> Result<(), &'static str>,
) {
    for branch in branches {
        if branch.uncreatable_reason.is_some() {
            continue;
        }
        let Some(dir) = branch.parentdir.as_deref() else {
            continue;
        };
        if let Err(reason) = check_dir(dir) {
            branch.allow_text_file = false;
            branch.allow_templates = false;
            branch.dir_unwritable_reason = Some(reason.to_string());
            branch.uncreatable_reason = Some(reason.to_string());
        }
    }
}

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
        assert_eq!(labels, vec!["テキストファイル", "My Note.md"]);
    }

    #[test]
    fn itemdata_without_parentdir_omits_templates() {
        let branches = plan_creation_branches("itemdata:hello").unwrap();
        let menu = creation_menu_items(&branches, &[sample_tpl()]);
        let labels: Vec<&str> = menu.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["テキストファイル"]);
    }

    #[test]
    fn parse_tag_or_type_input_splits_type_and_tag_by_colon() {
        assert_eq!(
            parse_tag_or_type_input("Mood", TagOrTypeMode::Either),
            Ok(ParsedTagOrType::Type(TagType::from("mood")))
        );
        assert_eq!(
            parse_tag_or_type_input("mood:", TagOrTypeMode::Either),
            Ok(ParsedTagOrType::Type(TagType::from("mood")))
        );
        assert_eq!(
            parse_tag_or_type_input("Project:alpha", TagOrTypeMode::Either),
            Ok(ParsedTagOrType::Tag(TypedTag::new("project", "alpha")))
        );
        assert!(
            parse_tag_or_type_input("mood", TagOrTypeMode::TagOnly).is_err()
        );
        assert!(
            parse_tag_or_type_input("mood:calm", TagOrTypeMode::TypeOnly)
                .is_err()
        );
        assert!(parse_tag_or_type_input("   ", TagOrTypeMode::Either).is_err());
        assert!(parse_tag_or_type_input("size", TagOrTypeMode::Either).is_err());
        assert!(
            parse_tag_or_type_input("size:10", TagOrTypeMode::Either).is_err()
        );
    }

    #[test]
    fn filter_create_type_candidates_stops_after_colon_and_sorts_prefixes() {
        let all = vec![
            "status".to_string(),
            "alpha_project".to_string(),
            "project".to_string(),
            "Project".to_string(),
            "priority".to_string(),
        ];
        assert_eq!(
            filter_create_type_candidates(&all, "pr"),
            vec!["priority", "project", "alpha_project"]
        );
        assert_eq!(
            filter_create_type_candidates(&all, "pro"),
            vec!["project", "alpha_project"]
        );
        assert!(filter_create_type_candidates(&all, "project:").is_empty());
        assert!(filter_create_type_candidates(&all, "project:a").is_empty());
    }

    #[test]
    fn file_def_and_system_constraints_narrow_capabilities() {
        let tpl_md = sample_tpl();
        let tpl_png = OsTemplate {
            display_name: "Blank.png".into(),
            filename: "Blank.png".into(),
            path: PathBuf::from("/tmp/tpl/Blank.png"),
        };
        let tpls = [tpl_md, tpl_png];

        let path_ok =
            plan_creation_branches("path:\"/tmp/d/note.md\"").unwrap();
        assert_eq!(path_ok[0].parentdir, Some(PathBuf::from("/tmp/d")));
        assert_eq!(path_ok[0].default_name.as_deref(), Some("note.md"));
        assert!(!path_ok[0].allow_item);
        assert!(!path_ok[0].allow_tag_def);
        assert!(!path_ok[0].allow_type_def);
        assert!(path_ok[0].allow_text_file);

        let ext = plan_creation_branches("extension:md").unwrap();
        assert_eq!(
            creation_menu_items(&ext, &tpls)
                .iter()
                .map(|m| m.label.as_str())
                .collect::<Vec<_>>(),
            vec!["テキストファイル", "My Note.md"]
        );

        let is_file = plan_creation_branches("is_dir:false").unwrap();
        assert!(!is_file[0].allow_item);
        assert!(is_file[0].allow_text_file);
        assert!(!is_file[0].allow_tag_def);

        let origin_file = plan_creation_branches("origin:file").unwrap();
        assert!(!origin_file[0].allow_item);
        assert!(origin_file[0].allow_text_file);

        for bad in [
            "path:\"relative/a.txt\"",
            "path:\"/tmp/*\"",
            "origin:builtin",
            "origin:plugin",
            "size:10",
            "hash:abc",
            "filelink:1",
            "definition:foo",
            "item_kind:unknown",
            "tag:size:10",
            "type:size",
            "tag:* & type:*",
            "mtime:1700000000 & tag:*",
            "itemfile:\"/tmp/a\" & item_kind:item",
        ] {
            let branches = plan_creation_branches(bad).unwrap();
            assert!(
                creation_menu_items(&branches, &tpls).is_empty(),
                "{bad} must be uncreatable"
            );
        }

        let concrete_tag =
            plan_creation_branches("tag:\"project:demo\"").unwrap();
        assert_eq!(
            concrete_tag[0].default_name.as_deref(),
            Some("project:demo")
        );
        assert_eq!(tag_or_type_mode_for(&concrete_tag), TagOrTypeMode::TagOnly);

        let concrete_type = plan_creation_branches("type:mood").unwrap();
        assert_eq!(concrete_type[0].default_name.as_deref(), Some("mood"));
        assert_eq!(
            tag_or_type_mode_for(&concrete_type),
            TagOrTypeMode::TypeOnly
        );
    }

    #[test]
    fn header_and_unwritable_notice_reflect_branches() {
        let mut single =
            plan_creation_branches("parentdir:\"/tmp/x\"").unwrap();
        assert_eq!(creation_menu_header(&single), "+新規作成 (/tmp/x)");
        assert_eq!(unwritable_file_notice(&single), None);

        validate_branch_dirs(&mut single, |_| Err("書き込み権限がありません"));
        assert_eq!(
            unwritable_file_notice(&single).as_deref(),
            Some("書き込み権限がありません")
        );
        assert!(creation_menu_items(&single, &[]).is_empty());

        let multi = plan_creation_branches(
            "parentdir:\"/tmp/a\" | parentdir:\"/tmp/b\"",
        )
        .unwrap();
        assert_eq!(creation_menu_header(&multi), "+新規作成");

        let mut dir_ok =
            crate::test_support::TempHome::new("new-item-writable");
        assert!(check_dir_writable(&dir_ok).is_ok());
        let missing = dir_ok.join("nope");
        assert_eq!(
            check_dir_writable(&missing),
            Err("ディレクトリが存在しません")
        );
        let _ = &mut dir_ok;
    }

    #[test]
    fn tag_or_type_inherits_name_constraint_without_affecting_item() {
        let branches = plan_creation_branches("name:Label & tag:*").unwrap();
        let def_tags = def_inherited_tags(&branches[0]);
        assert!(def_tags.contains(&TypedTag::new(SType::Name, "Label")));
        assert!(!branches[0]
            .tags
            .contains(&TypedTag::new(SType::Name, "Label")));
    }
}
