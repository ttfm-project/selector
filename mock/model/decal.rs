use std::collections::BTreeMap;

use ttfm::tag::TagRegistry;
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TagType, TypedTag};

use super::new_item::PROVISIONAL_ITEM_NAME;
use super::tags::{format_tag_display, item_title, tag_text};

thread_local! {
    static REGISTRY: TagRegistry = TagRegistry::with_standard();
}

#[derive(Clone, Debug, PartialEq)]
pub enum DecalEntryKind {
    Tag(TypedTag),
    FileLink {
        source_id: ItemId,
        display: String,
        source_type: SType,
        source_path: String,
    },
    Name(TypedTag),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecalEntry {
    pub kind: DecalEntryKind,
    pub display: String,
    pub explicit_only: bool,
    pub is_special: bool,
}

impl DecalEntry {
    fn tag_type(&self) -> TagType {
        match &self.kind {
            DecalEntryKind::Tag(tag) | DecalEntryKind::Name(tag) => {
                tag.tag_type()
            }
            DecalEntryKind::FileLink { source_type, .. } => {
                TagType::Base(*source_type)
            }
        }
    }

    fn exclusion_expr(&self) -> String {
        match &self.kind {
            DecalEntryKind::Tag(tag) | DecalEntryKind::Name(tag) => {
                tag_text(tag)
            }
            DecalEntryKind::FileLink {
                source_type,
                source_path,
                ..
            } => tag_text(&TypedTag::new(*source_type, source_path.as_str())),
        }
    }
}

fn is_transferable(tag_type: &TagType) -> bool {
    REGISTRY.with(|reg| reg.edit_of(tag_type).is_ok_and(|e| e.can_transfer()))
}

fn is_auto_name(tag: &TypedTag) -> bool {
    if tag.tag_type() != TagType::Base(SType::Name) {
        return false;
    }
    let raw = tag.as_str();
    let stripped = raw.strip_suffix(".gz").unwrap_or(&raw);
    stripped == PROVISIONAL_ITEM_NAME
}

fn push_unique_entry(target: &mut Vec<DecalEntry>, entry: DecalEntry) {
    if !target.iter().any(|existing| existing.kind == entry.kind) {
        target.push(entry);
    }
}

fn collect_item_filelink(
    item: &Item,
    to_ids: &[ItemId],
    out: &mut Vec<DecalEntry>,
) {
    if !item.id.is_file() || to_ids.contains(&item.id) {
        return;
    }
    let found = item.tags.entries.iter().find(|e| {
        matches!(
            e.typed_tag.tag_type(),
            TagType::Base(SType::Path | SType::Itemfile)
        )
    });
    let Some(entry) = found else {
        return;
    };
    let source_type = match entry.typed_tag.tag_type() {
        TagType::Base(SType::Itemfile) => SType::Itemfile,
        _ => SType::Path,
    };
    let title = item_title(item);
    let source_path = entry.typed_tag.as_str();
    push_unique_entry(
        out,
        DecalEntry {
            kind: DecalEntryKind::FileLink {
                source_id: item.id,
                display: title.clone(),
                source_type,
                source_path,
            },
            display: format!(
                "filelink:{title} (TypeQuery: {}:)",
                source_type.as_str()
            ),
            explicit_only: false,
            is_special: true,
        },
    );
}

fn collect_item_names(item: &Item, out: &mut Vec<DecalEntry>) {
    let mut found_entry = false;
    for entry in &item.tags.entries {
        if entry.typed_tag.tag_type() != TagType::Base(SType::Name) {
            continue;
        }
        found_entry = true;
        if !matches!(entry.origin, Origin::User | Origin::File)
            || is_auto_name(&entry.typed_tag)
        {
            continue;
        }
        let val = entry.typed_tag.as_str();
        push_unique_entry(
            out,
            DecalEntry {
                kind: DecalEntryKind::Name(entry.typed_tag.clone()),
                display: format!("name:{val} (明示指定時のみ)"),
                explicit_only: true,
                is_special: true,
            },
        );
    }
    if found_entry || item.item_kind != ItemKind::File {
        return;
    }
    for tag in &item.representative.tags {
        if tag.tag_type() == TagType::Base(SType::Name) && !is_auto_name(tag) {
            let val = tag.as_str();
            push_unique_entry(
                out,
                DecalEntry {
                    kind: DecalEntryKind::Name(tag.clone()),
                    display: format!("name:{val} (明示指定時のみ)"),
                    explicit_only: true,
                    is_special: true,
                },
            );
        }
    }
}

/// Collect transferable tags, filelinks, and explicit-only names from `from`.
pub fn collect_decal_entries(
    from_items: &[Item],
    to_ids: &[ItemId],
) -> Vec<DecalEntry> {
    let mut normal = Vec::new();
    let mut filelinks = Vec::new();
    let mut names = Vec::new();
    for item in from_items {
        collect_item_filelink(item, to_ids, &mut filelinks);
        collect_item_names(item, &mut names);
        for entry in &item.tags.entries {
            let ty = entry.typed_tag.tag_type();
            if matches!(
                ty,
                TagType::Base(
                    SType::Path
                        | SType::Itemfile
                        | SType::Itemdata
                        | SType::Name
                )
            ) {
                continue;
            }
            if !is_transferable(&ty) {
                continue;
            }
            push_unique_entry(
                &mut normal,
                DecalEntry {
                    display: format_tag_display(&entry.typed_tag),
                    kind: DecalEntryKind::Tag(entry.typed_tag.clone()),
                    explicit_only: false,
                    is_special: false,
                },
            );
        }
    }
    normal.extend(filelinks);
    normal.extend(names);
    normal
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecalTypeQuery {
    Pattern {
        tag_type: String,
        label: Option<String>,
    },
    Union(Box<DecalTypeQuery>, Box<DecalTypeQuery>),
    Difference(Box<DecalTypeQuery>, Box<DecalTypeQuery>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GlobAtom {
    Ch(char),
    Any,
    Star,
}

fn lex_glob(pattern: &str) -> Vec<GlobAtom> {
    let mut atoms = Vec::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    atoms.push(GlobAtom::Ch(next));
                }
            }
            '*' => atoms.push(GlobAtom::Star),
            '?' => atoms.push(GlobAtom::Any),
            other => atoms.push(GlobAtom::Ch(other)),
        }
    }
    atoms
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let pat = lex_glob(pattern);
    let txt: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < txt.len() {
        if pi < pat.len()
            && matches!(pat[pi], GlobAtom::Any | GlobAtom::Ch(_))
            && (pat[pi] == GlobAtom::Any || pat[pi] == GlobAtom::Ch(txt[ti]))
        {
            pi += 1;
            ti += 1;
        } else if pi < pat.len() && pat[pi] == GlobAtom::Star {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            let next_st = st + 1;
            star = Some((sp, next_st));
            ti = next_st;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == GlobAtom::Star {
        pi += 1;
    }
    pi == pat.len()
}

fn literal_name(pattern: &str) -> Option<String> {
    let mut out = String::new();
    for atom in lex_glob(pattern) {
        let GlobAtom::Ch(c) = atom else {
            return None;
        };
        out.push(c);
    }
    Some(out)
}

impl DecalTypeQuery {
    fn matches_mode(&self, tag: &TypedTag, require_literal: bool) -> bool {
        match self {
            Self::Pattern { tag_type, label } => {
                let ty = tag.tag_type();
                let name = ty.as_str();
                let type_ok = if require_literal {
                    literal_name(tag_type).is_some_and(|n| n == name)
                } else {
                    glob_match(tag_type, name)
                };
                type_ok
                    && label
                        .as_ref()
                        .is_none_or(|l| glob_match(l, &tag.as_str()))
            }
            Self::Union(a, b) => {
                a.matches_mode(tag, require_literal)
                    || b.matches_mode(tag, require_literal)
            }
            Self::Difference(a, b) => {
                a.matches_mode(tag, require_literal)
                    && !b.matches_mode(tag, false)
            }
        }
    }

    pub fn matches_entry(&self, entry: &DecalEntry) -> bool {
        match &entry.kind {
            DecalEntryKind::Tag(tag) => self.matches_mode(tag, false),
            DecalEntryKind::FileLink {
                source_type,
                source_path,
                ..
            } => {
                let tag = TypedTag::new(*source_type, source_path.as_str());
                self.matches_mode(&tag, false)
            }
            DecalEntryKind::Name(tag) => self.matches_mode(tag, true),
        }
    }
}

struct Parser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while self.chars.peek().is_some_and(|c| c.is_whitespace()) {
            self.chars.next();
        }
    }

    fn read_quoted(&mut self) -> Result<String, String> {
        self.chars.next(); // opening '"'
        let mut out = String::new();
        while let Some(c) = self.chars.next() {
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let Some(escaped) = self.chars.next() else {
                        return Err("引用符内のエスケープが未完了です".into());
                    };
                    if matches!(escaped, '*' | '?' | '\\') {
                        out.push('\\');
                    }
                    out.push(escaped);
                }
                other => out.push(other),
            }
        }
        Err("引用符が閉じられていません".into())
    }

    fn read_atom(&mut self, stop_colon: bool) -> Result<String, String> {
        self.skip_ws();
        if self.chars.peek() == Some(&'"') {
            return self.read_quoted();
        }
        let mut out = String::new();
        while let Some(&c) = self.chars.peek() {
            let stop = c.is_whitespace()
                || matches!(c, '|' | '-' | '(' | ')')
                || (stop_colon && c == ':');
            if stop {
                break;
            }
            self.chars.next();
            if c == '\\' {
                out.push(c);
                if let Some(next) = self.chars.next() {
                    out.push(next);
                }
                continue;
            }
            out.push(c);
        }
        Ok(out)
    }

    fn parse_term(&mut self) -> Result<DecalTypeQuery, String> {
        self.skip_ws();
        if self.chars.peek() == Some(&'(') {
            self.chars.next();
            let inner = self.parse_set()?;
            self.skip_ws();
            if self.chars.next() != Some(')') {
                return Err("閉じ括弧 ')' がありません".into());
            }
            return Ok(inner);
        }
        let tag_type = self.read_atom(true)?;
        if tag_type.is_empty() {
            return Err("Type 名が必要です".into());
        }
        if self.chars.next() != Some(':') {
            return Err(format!("'{tag_type}' の後に ':' が必要です"));
        }
        let next = self.chars.peek().copied();
        let has_label = next.is_some_and(|c| {
            !c.is_whitespace() && !matches!(c, '|' | '-' | '(' | ')')
        });
        let label = if has_label {
            Some(self.read_atom(false)?)
        } else {
            None
        };
        Ok(DecalTypeQuery::Pattern { tag_type, label })
    }

    fn parse_set(&mut self) -> Result<DecalTypeQuery, String> {
        let mut acc = self.parse_term()?;
        loop {
            self.skip_ws();
            let op = match self.chars.peek().copied() {
                Some('|') => '|',
                Some('-') => '-',
                _ => break,
            };
            self.chars.next();
            let rhs = Box::new(self.parse_term()?);
            acc = if op == '|' {
                DecalTypeQuery::Union(Box::new(acc), rhs)
            } else {
                DecalTypeQuery::Difference(Box::new(acc), rhs)
            };
        }
        Ok(acc)
    }
}

/// Parse a TTFM `TypeQuery` expression for live checkbox synchronization.
pub fn parse_type_query(raw: &str) -> Result<DecalTypeQuery, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("TypeQuery を入力してください".into());
    }
    let mut parser = Parser {
        chars: trimmed.chars().peekable(),
    };
    let parsed = parser.parse_set()?;
    parser.skip_ws();
    if let Some(ch) = parser.chars.peek() {
        return Err(format!("予期しない文字 '{ch}' があります"));
    }
    Ok(parsed)
}

fn format_exclusion_list(exclusions: &[String]) -> Option<String> {
    match exclusions {
        [] => None,
        [only] => Some(only.clone()),
        many => Some(format!("({})", many.join(" | "))),
    }
}

fn collect_type_set_exprs(
    entries: &[DecalEntry],
    selected: &[bool],
) -> (Vec<String>, Vec<String>) {
    let mut groups: BTreeMap<String, Vec<(bool, String)>> = BTreeMap::new();
    for (entry, &checked) in entries.iter().zip(selected) {
        if entry.explicit_only {
            continue;
        }
        let key = entry.tag_type().to_string();
        groups
            .entry(key)
            .or_default()
            .push((checked, entry.exclusion_expr()));
    }
    let mut exclusions = Vec::new();
    let mut inclusions = Vec::new();
    for (ty, items) in groups {
        if items.iter().all(|(checked, _)| !checked) {
            exclusions.push(format!("{ty}:"));
            continue;
        }
        if items.iter().all(|(checked, _)| *checked) {
            inclusions.push(format!("{ty}:"));
        } else {
            for (checked, expr) in &items {
                if *checked && !inclusions.contains(expr) {
                    inclusions.push(expr.clone());
                }
            }
        }
        for (checked, expr) in items {
            if !checked && !exclusions.contains(&expr) {
                exclusions.push(expr);
            }
        }
    }
    (exclusions, inclusions)
}

/// Build a canonical shortest TTFM `TypeQuery` matching the checked `entries`.
pub fn build_type_query_from_selection(
    entries: &[DecalEntry],
    selected: &[bool],
) -> String {
    let any_selected = selected.iter().copied().any(|v| v);
    if !any_selected {
        return String::new();
    }
    let any_non_explicit = entries
        .iter()
        .zip(selected)
        .any(|(e, &on)| !e.explicit_only && on);
    let name_items: Vec<(bool, String)> = entries
        .iter()
        .zip(selected)
        .filter(|(e, _)| e.explicit_only)
        .map(|(e, &on)| (on, e.exclusion_expr()))
        .collect();
    let any_name = name_items.iter().any(|(on, _)| *on);
    let unchecked_names: Vec<String> = name_items
        .iter()
        .filter(|(on, _)| !on)
        .map(|(_, expr)| expr.clone())
        .collect();
    let name_expr = if !any_name {
        None
    } else if let Some(ex) = format_exclusion_list(&unchecked_names) {
        Some(format!("name: - {ex}"))
    } else {
        Some("name:".to_string())
    };
    if !any_non_explicit {
        return name_expr.unwrap_or_default();
    }
    let (exclusions, inclusions) = collect_type_set_exprs(entries, selected);
    let sub_base = match format_exclusion_list(&exclusions) {
        None => "*:".to_string(),
        Some(ex) => format!("*: - {ex}"),
    };
    let pos_base = inclusions.join(" | ");
    let base = if !pos_base.is_empty() && pos_base.len() < sub_base.len() {
        pos_base
    } else {
        sub_base
    };
    match name_expr {
        None => base,
        Some(ne) if ne.contains(" - ") => format!("{base} | ({ne})"),
        Some(ne) => format!("{base} | {ne}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_file_source(id: i64, name: &str, path: &str) -> Item {
        let mut item = Item::new_empty(
            ItemId::Stored(Origin::File.block_lo() + id),
            ItemKind::File,
        );
        item.tags
            .push(TypedTag::new(SType::Path, path), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Name, name), Origin::File);
        item.tags
            .push(TypedTag::new("project", "alpha"), Origin::User);
        item.tags
            .push(TypedTag::new("project", "beta"), Origin::User);
        item.tags
            .push(TypedTag::new("status", "todo"), Origin::User);
        item
    }

    #[test]
    fn collect_decal_entries_partitions_normal_filelink_and_name() {
        let src = mk_file_source(1, "cat.png", "/tmp/cat.png");
        let entries = collect_decal_entries(&[src], &[ItemId::Stored(99)]);
        assert_eq!(entries.len(), 5);
        assert!(!entries[0].is_special);
        assert!(!entries[1].is_special);
        assert!(!entries[2].is_special);
        assert!(matches!(entries[3].kind, DecalEntryKind::FileLink { .. }));
        assert!(entries[3].is_special);
        assert!(!entries[3].explicit_only);
        assert!(matches!(entries[4].kind, DecalEntryKind::Name(_)));
        assert!(entries[4].explicit_only);
    }

    #[test]
    fn collect_decal_entries_skips_provisional_name_and_self_filelink() {
        let mut src = mk_file_source(2, PROVISIONAL_ITEM_NAME, "/tmp/tmp.txt");
        let self_id = src.id;
        src.tags
            .push(TypedTag::new(SType::Size, 123_i64), Origin::Builtin);
        let entries = collect_decal_entries(&[src], &[self_id]);
        assert!(!entries
            .iter()
            .any(|e| matches!(e.kind, DecalEntryKind::Name(_))));
        assert!(!entries
            .iter()
            .any(|e| matches!(e.kind, DecalEntryKind::FileLink { .. })));
        assert!(!entries.iter().any(|e| e.display.starts_with("size:")));
    }

    #[test]
    fn type_query_round_trips_every_selection_pattern() {
        let src = mk_file_source(3, "a.txt", "/tmp/a.txt");
        let entries = collect_decal_entries(&[src], &[ItemId::Stored(99)]);
        assert_eq!(entries.len(), 5);
        for mask in 0..(1_usize << entries.len()) {
            let selected: Vec<bool> =
                (0..entries.len()).map(|i| (mask & (1 << i)) != 0).collect();
            let q = build_type_query_from_selection(&entries, &selected);
            if mask == 0 {
                assert!(q.is_empty());
                continue;
            }
            let parsed = parse_type_query(&q)
                .unwrap_or_else(|err| panic!("failed to parse {q:?}: {err}"));
            let actual: Vec<bool> =
                entries.iter().map(|e| parsed.matches_entry(e)).collect();
            assert_eq!(actual, selected, "mask={mask} query={q:?}");
        }
        assert_eq!(
            build_type_query_from_selection(
                &entries,
                &[false, false, true, false, false],
            ),
            "status:"
        );
        assert_eq!(
            build_type_query_from_selection(
                &entries,
                &[true, false, false, false, false],
            ),
            "project:alpha"
        );
        assert_eq!(
            build_type_query_from_selection(
                &entries,
                &[true, false, true, false, false],
            ),
            "project:alpha | status:"
        );
        assert_eq!(
            build_type_query_from_selection(
                &entries,
                &[false, true, true, true, false],
            ),
            "*: - project:alpha"
        );
    }

    #[test]
    fn parse_type_query_handles_quotes_wildcards_and_errors() {
        let q = parse_type_query("*: - (project:\"foo bar\" | path:)").unwrap();
        let spaced = DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("project", "foo bar")),
            display: "project:foo bar".into(),
            explicit_only: false,
            is_special: false,
        };
        let other = DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("project", "baz")),
            display: "project:baz".into(),
            explicit_only: false,
            is_special: false,
        };
        assert!(!q.matches_entry(&spaced));
        assert!(q.matches_entry(&other));

        let star = parse_type_query("*:").unwrap();
        let name = DecalEntry {
            kind: DecalEntryKind::Name(TypedTag::new(SType::Name, "a.txt")),
            display: "name:a.txt".into(),
            explicit_only: true,
            is_special: true,
        };
        assert!(!star.matches_entry(&name));
        assert!(parse_type_query("name:").unwrap().matches_entry(&name));
        assert!(parse_type_query("").is_err());
        assert!(parse_type_query("*: - (").is_err());
        assert!(parse_type_query("project").is_err());
    }
}
