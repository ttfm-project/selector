use std::path::{Path, PathBuf};

use relm4::gtk::gio;
use relm4::gtk::prelude::FileExt;
use ttfm::query::{BasicOp, ComparisonOp, Operand};
use ttfm::types::SType;
use ttfm::{QueryNode, TagType, TypedTag};

use super::tags::{definable_tag, definable_type, is_editable};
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

mod exec;

pub use self::exec::{
    branch_supports_choice, build_create_spec, creation_menu_header,
    creation_menu_items, def_inherited_tags, default_name_for_choice,
    filter_create_type_candidates, parse_tag_or_type_input,
    plan_creation_branches, tag_or_type_mode_for, unwritable_file_notice,
    validate_creation_filename,
};

#[cfg(test)]
mod tests;
