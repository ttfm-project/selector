use relm4::gtk::glib;
use ttfm::types::SType;
use ttfm::{TagType, TypedTag};

use super::env::PathEnv;
use super::preflight::{EditSide, ErrorField, ValidationError};
use super::SerialSep;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PathParts {
    pub(super) drv: String,
    pub(super) dir: String,
    pub(super) stem: String,
    pub(super) ext: String,
    pub(super) windows_sep: bool,
}

pub(super) fn has_windows_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

pub(super) fn is_absolute_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.starts_with('/') || has_windows_drive_prefix(trimmed)
}

pub(super) fn split_filename(filename: &str) -> (String, String) {
    if filename.is_empty() {
        return (String::new(), String::new());
    }
    if let Some((stem, ext)) = filename.split_once('.') {
        if !stem.is_empty() {
            return (stem.to_string(), ext.to_string());
        }
    }
    (filename.to_string(), String::new())
}

pub(super) fn split_segments(rest: &str) -> Vec<&str> {
    rest.split(['/', '\\']).filter(|s| !s.is_empty()).collect()
}

pub(super) fn format_drv_on_commit(raw: &str, windows_sep: bool) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed == "/" {
        return "/".to_string();
    }
    let win = windows_sep || has_windows_drive_prefix(trimmed);
    let sep = if win { '\\' } else { '/' };
    let core = trimmed.trim_end_matches(['/', '\\']);
    if core.is_empty() {
        return sep.to_string();
    }
    let normalized = if win {
        core.replace('/', "\\")
    } else {
        core.replace('\\', "/")
    };
    format!("{normalized}{sep}")
}

pub(super) fn format_dir_on_commit(raw: &str, windows_sep: bool) -> String {
    let segs = split_segments(raw.trim());
    if segs.is_empty() {
        return String::new();
    }
    let sep = if windows_sep { '\\' } else { '/' };
    let sep_str = sep.to_string();
    format!("{}{sep}", segs.join(&sep_str))
}

pub(super) fn format_ext_on_commit(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with('.') {
        trimmed.to_string()
    } else {
        format!(".{trimmed}")
    }
}

fn split_dir_and_file(
    segs: &[&str],
    dir_only: bool,
    windows_sep: bool,
) -> (String, String, String) {
    let sep = if windows_sep { "\\" } else { "/" };
    if dir_only {
        let dir = format_dir_on_commit(&segs.join(sep), windows_sep);
        return (dir, String::new(), String::new());
    }
    let Some((&filename, dir_segs)) = segs.split_last() else {
        return (String::new(), String::new(), String::new());
    };
    let (stem, raw_ext) = split_filename(filename);
    let dir = format_dir_on_commit(&dir_segs.join(sep), windows_sep);
    let ext = format_ext_on_commit(&raw_ext);
    (dir, stem, ext)
}

fn longest_matching_mount<'a>(
    segs: &[&str],
    mounts: &'a [String],
) -> Option<(String, usize)> {
    let mut best: Option<(String, usize)> = None;
    for raw in mounts {
        let trimmed = raw.trim();
        if !trimmed.starts_with('/') || has_windows_drive_prefix(trimmed) {
            continue;
        }
        let m_segs = split_segments(trimmed);
        if m_segs.is_empty() || m_segs.len() > segs.len() {
            continue;
        }
        if segs[..m_segs.len()] != m_segs[..] {
            continue;
        }
        let is_longer = best
            .as_ref()
            .is_none_or(|(_, best_len)| m_segs.len() > *best_len);
        if is_longer {
            best = Some((format_drv_on_commit(trimmed, false), m_segs.len()));
        }
    }
    best
}

pub(super) fn split_path_with_mounts(
    raw: &str,
    dir_only: bool,
    mounts: &[String],
) -> PathParts {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PathParts {
            drv: String::new(),
            dir: String::new(),
            stem: String::new(),
            ext: String::new(),
            windows_sep: false,
        };
    }
    if has_windows_drive_prefix(trimmed) {
        let drv = format_drv_on_commit(&trimmed[..2], true);
        let segs = split_segments(&trimmed[2..]);
        let (dir, stem, ext) = split_dir_and_file(&segs, dir_only, true);
        return PathParts {
            drv,
            dir,
            stem,
            ext,
            windows_sep: true,
        };
    }
    if !trimmed.starts_with('/') {
        let segs = split_segments(trimmed);
        let (dir, stem, ext) = split_dir_and_file(&segs, dir_only, false);
        return PathParts {
            drv: String::new(),
            dir,
            stem,
            ext,
            windows_sep: false,
        };
    }
    let segs = split_segments(trimmed);
    if segs.is_empty() {
        return PathParts {
            drv: "/".to_string(),
            dir: String::new(),
            stem: String::new(),
            ext: String::new(),
            windows_sep: false,
        };
    }
    if let Some((drv, prefix_len)) = longest_matching_mount(&segs, mounts) {
        let (dir, stem, ext) =
            split_dir_and_file(&segs[prefix_len..], dir_only, false);
        return PathParts {
            drv,
            dir,
            stem,
            ext,
            windows_sep: false,
        };
    }
    let (dir, stem, ext) = split_dir_and_file(&segs, dir_only, false);
    PathParts {
        drv: "/".to_string(),
        dir,
        stem,
        ext,
        windows_sep: false,
    }
}

pub(super) fn join_path(parts: &PathParts, dir_only: bool) -> String {
    let drv = format_drv_on_commit(&parts.drv, parts.windows_sep);
    let dir = format_dir_on_commit(&parts.dir, parts.windows_sep);
    let base = format!("{drv}{dir}");
    if dir_only {
        return base;
    }
    let stem = parts.stem.trim();
    let ext = format_ext_on_commit(&parts.ext);
    format!("{base}{stem}{ext}")
}

pub(super) fn normalize_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if has_windows_drive_prefix(trimmed) {
        let drv = trimmed[..2].to_ascii_lowercase();
        let rest = split_segments(&trimmed[2..])
            .join("\\")
            .to_ascii_lowercase();
        return if rest.is_empty() {
            format!("{drv}\\")
        } else {
            format!("{drv}\\{rest}")
        };
    }
    if trimmed.starts_with('/') {
        let segs = split_segments(trimmed);
        return if segs.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", segs.join("/"))
        };
    }
    split_segments(trimmed).join("/")
}

pub(super) fn parent_dir_of(path: &str, dir_only: bool) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    if dir_only {
        return Some(trimmed.to_string());
    }
    if has_windows_drive_prefix(trimmed) {
        let drv = &trimmed[..2];
        let segs = split_segments(&trimmed[2..]);
        if segs.len() <= 1 {
            return Some(format!("{drv}\\"));
        }
        return Some(format!("{drv}\\{}", segs[..segs.len() - 1].join("\\")));
    }
    if trimmed.starts_with('/') {
        let segs = split_segments(trimmed);
        if segs.len() <= 1 {
            return Some("/".to_string());
        }
        return Some(format!("/{}", segs[..segs.len() - 1].join("/")));
    }
    None
}

pub(super) fn join_dir_and_name(dir: &str, filename: &str) -> String {
    let trimmed = dir.trim();
    let sep = if has_windows_drive_prefix(trimmed) {
        '\\'
    } else {
        '/'
    };
    let clean = trimmed.trim_end_matches(['/', '\\']);
    if clean.is_empty() || clean == "/" {
        return format!("/{filename}");
    }
    format!("{clean}{sep}{filename}")
}

pub(super) fn is_descendant_path(parent: &str, candidate: &str) -> bool {
    let p = normalize_path(parent);
    let c = normalize_path(candidate);
    if p.is_empty() || c.is_empty() || p == c {
        return false;
    }
    let sep = if has_windows_drive_prefix(&p) {
        '\\'
    } else {
        '/'
    };
    if p == "/" || (has_windows_drive_prefix(&p) && p.ends_with('\\')) {
        return c.starts_with(&p);
    }
    let prefix = format!("{p}{sep}");
    c.starts_with(&prefix)
}

pub(super) fn drv_exists(parts: &PathParts, env: &dyn PathEnv) -> bool {
    let drv = format_drv_on_commit(&parts.drv, parts.windows_sep);
    if drv.is_empty() || !is_absolute_path(&drv) {
        return false;
    }
    env.has_dir(&drv)
}

pub(super) fn has_glob(pattern: &str) -> bool {
    pattern.contains('*') || pattern.contains('?')
}

pub(super) fn count_captures(pattern: &str) -> usize {
    pattern.chars().filter(|&c| c == '*' || c == '?').count()
}

pub(super) fn max_capture_ref(template: &str) -> Result<usize, &'static str> {
    let mut chars = template.chars().peekable();
    let mut max_ref = 0usize;
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'{') {
            chars.next();
            continue;
        }
        if ch != '{' {
            continue;
        }
        let mut digits = String::new();
        let mut closed = false;
        while let Some(&next) = chars.peek() {
            if next.is_ascii_digit() {
                digits.push(next);
                chars.next();
            } else if next == '}' {
                chars.next();
                closed = true;
                break;
            } else {
                break;
            }
        }
        if !closed || digits.is_empty() {
            continue;
        }
        let Ok(n) = digits.parse::<usize>() else {
            return Err("参照番号が大きすぎます");
        };
        if n == 0 {
            return Err("参照番号 {0} は使えません（{1} から始めてください）");
        }
        max_ref = max_ref.max(n);
    }
    Ok(max_ref)
}

fn capture_glob_rec(
    pat: &[char],
    txt: &[char],
    pi: usize,
    ti: usize,
    caps: &mut Vec<String>,
) -> bool {
    if pi == pat.len() {
        return ti == txt.len();
    }
    match pat[pi] {
        '*' => {
            for len in 0..=(txt.len() - ti) {
                let seg: String = txt[ti..ti + len].iter().collect();
                caps.push(seg);
                if capture_glob_rec(pat, txt, pi + 1, ti + len, caps) {
                    return true;
                }
                caps.pop();
            }
            false
        }
        '?' => {
            if ti >= txt.len() {
                return false;
            }
            caps.push(txt[ti].to_string());
            if capture_glob_rec(pat, txt, pi + 1, ti + 1, caps) {
                return true;
            }
            caps.pop();
            false
        }
        expected => {
            ti < txt.len()
                && txt[ti] == expected
                && capture_glob_rec(pat, txt, pi + 1, ti + 1, caps)
        }
    }
}

pub(super) fn capture_glob(pattern: &str, text: &str) -> Option<Vec<String>> {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let mut caps = Vec::new();
    capture_glob_rec(&pat, &txt, 0, 0, &mut caps).then_some(caps)
}

pub(super) fn expand_template(template: &str, captures: &[String]) -> String {
    let mut chars = template.chars().peekable();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'{') {
            chars.next();
            out.push('{');
            continue;
        }
        if ch != '{' {
            out.push(ch);
            continue;
        }
        let mut digits = String::new();
        let mut closed = false;
        while let Some(&next) = chars.peek() {
            if next.is_ascii_digit() {
                digits.push(next);
                chars.next();
            } else if next == '}' {
                chars.next();
                closed = true;
                break;
            } else {
                break;
            }
        }
        if closed && !digits.is_empty() {
            if let Ok(n) = digits.parse::<usize>() {
                if n >= 1 && n <= captures.len() {
                    out.push_str(&captures[n - 1]);
                    continue;
                }
            }
        }
        out.push('{');
        out.push_str(&digits);
        if closed {
            out.push('}');
        }
    }
    out
}

pub(super) fn can_enable_serial_for(parts: &PathParts, is_multi: bool) -> bool {
    let no_bad = !parts.stem.contains('.')
        && !parts.stem.contains('/')
        && !parts.stem.contains('\\');
    if is_multi {
        no_bad
    } else {
        !parts.stem.trim().is_empty() && no_bad
    }
}

pub(super) fn parts_has_glob(parts: &PathParts) -> bool {
    has_glob(&parts.drv)
        || has_glob(&parts.dir)
        || has_glob(&parts.stem)
        || has_glob(&parts.ext)
}

pub(super) fn count_parts_captures(parts: &PathParts) -> usize {
    count_captures(&parts.drv)
        + count_captures(&parts.dir)
        + count_captures(&parts.stem)
        + count_captures(&parts.ext)
}

pub(super) fn max_parts_capture_ref(
    parts: &PathParts,
) -> Result<usize, &'static str> {
    let mut max_ref = 0usize;
    for part in [&parts.drv, &parts.dir, &parts.stem, &parts.ext] {
        max_ref = max_ref.max(max_capture_ref(part)?);
    }
    Ok(max_ref)
}

pub(super) fn common_parts_of(
    paths: &[String],
    mounts: &[String],
) -> PathParts {
    let split: Vec<PathParts> = paths
        .iter()
        .map(|p| split_path_with_mounts(p, false, mounts))
        .collect();
    let Some(first) = split.first() else {
        return PathParts {
            drv: String::new(),
            dir: String::new(),
            stem: String::new(),
            ext: String::new(),
            windows_sep: false,
        };
    };
    let same = |get: fn(&PathParts) -> &str| -> String {
        let first_val = get(first);
        if split.iter().all(|p| get(p) == first_val) {
            first_val.to_string()
        } else {
            String::new()
        }
    };
    PathParts {
        drv: same(|p| &p.drv),
        dir: same(|p| &p.dir),
        stem: same(|p| &p.stem),
        ext: same(|p| &p.ext),
        windows_sep: first.windows_sep,
    }
}

pub(super) fn format_part_placeholder(values: &[String]) -> Option<String> {
    let mut unique: Vec<&str> = Vec::new();
    for v in values {
        let trimmed = v.trim();
        if trimmed.is_empty() || unique.contains(&trimmed) {
            continue;
        }
        unique.push(trimmed);
    }
    if unique.is_empty() {
        return None;
    }
    if unique.len() <= 3 {
        return Some(unique.join(", "));
    }
    Some(format!(
        "{}, {}, ..., {}",
        unique[0],
        unique[1],
        unique[unique.len() - 1]
    ))
}

fn format_ext_from_expanded(raw: &str) -> String {
    let mut collapsed = raw.trim().to_string();
    while collapsed.contains("..") {
        collapsed = collapsed.replace("..", ".");
    }
    let clean = collapsed.trim_matches('.');
    if clean.is_empty() {
        String::new()
    } else {
        format!(".{clean}")
    }
}

pub(super) fn match_from_parts(
    src_parts: &PathParts,
    pat: &PathParts,
) -> Option<Vec<String>> {
    let mut caps = Vec::new();
    if !pat.drv.trim().is_empty() {
        let drv_pat = format_drv_on_commit(&pat.drv, src_parts.windows_sep);
        caps.extend(capture_glob(&drv_pat, &src_parts.drv)?);
    }
    if !pat.dir.trim().is_empty() {
        let dir_pat = format_dir_on_commit(&pat.dir, src_parts.windows_sep);
        caps.extend(capture_glob(&dir_pat, &src_parts.dir)?);
    }
    if !pat.stem.trim().is_empty() {
        caps.extend(capture_glob(pat.stem.trim(), &src_parts.stem)?);
    }
    if !pat.ext.trim().is_empty() {
        let ext_pat = format_ext_on_commit(&pat.ext);
        caps.extend(capture_glob(&ext_pat, &src_parts.ext)?);
    }
    Some(caps)
}

pub(super) fn expand_to_from_parts(
    src_parts: &PathParts,
    to_pat: &PathParts,
    caps: &[String],
    has_from_glob: bool,
) -> String {
    let drv = if to_pat.drv.trim().is_empty() {
        src_parts.drv.clone()
    } else if has_from_glob {
        expand_template(&to_pat.drv, caps)
    } else {
        let orig = src_parts.drv.trim_end_matches(['/', '\\']).to_string();
        expand_template(&to_pat.drv, &[orig])
    };
    let dir = if to_pat.dir.trim().is_empty() {
        src_parts.dir.clone()
    } else if has_from_glob {
        expand_template(&to_pat.dir, caps)
    } else {
        expand_template(&to_pat.dir, &[src_parts.dir.clone()])
    };
    let stem = if to_pat.stem.trim().is_empty() {
        src_parts.stem.clone()
    } else if has_from_glob {
        expand_template(&to_pat.stem, caps)
    } else {
        expand_template(&to_pat.stem, &[src_parts.stem.clone()])
    };
    let ext = if to_pat.ext.trim().is_empty() {
        src_parts.ext.clone()
    } else if has_from_glob {
        format_ext_from_expanded(&expand_template(&to_pat.ext, caps))
    } else {
        let orig_ext = src_parts
            .ext
            .strip_prefix('.')
            .unwrap_or(&src_parts.ext)
            .to_string();
        format_ext_from_expanded(&expand_template(&to_pat.ext, &[orig_ext]))
    };
    let windows_sep = has_windows_drive_prefix(drv.trim());
    join_path(
        &PathParts {
            drv,
            dir,
            stem,
            ext,
            windows_sep,
        },
        false,
    )
}

pub(super) fn validate_file_parts_multi(
    parts: &PathParts,
    side: EditSide,
) -> Option<ValidationError> {
    if parts.stem.contains('.') {
        return Some(ValidationError::new(
            side,
            ErrorField::Stem,
            "name に '.' は使えません（拡張子は ext 欄で指定してください）",
        ));
    }
    if parts.stem.contains('/') || parts.stem.contains('\\') {
        return Some(ValidationError::new(
            side,
            ErrorField::Stem,
            "name に '/' や '\\' は使えません",
        ));
    }
    let ext_trimmed = parts.ext.trim();
    if ext_trimmed == "." {
        return Some(ValidationError::new(
            side,
            ErrorField::Ext,
            "ext を入力してください",
        ));
    }
    let ext_body = ext_trimmed.strip_prefix('.').unwrap_or(ext_trimmed);
    if ext_body.contains('/') || ext_body.contains('\\') {
        return Some(ValidationError::new(
            side,
            ErrorField::Ext,
            "ext に '/' や '\\' は使えません",
        ));
    }
    if ext_body.starts_with('.')
        || ext_body.ends_with('.')
        || ext_body.contains("..")
    {
        return Some(ValidationError::new(
            side,
            ErrorField::Ext,
            "ext の形式が正しくありません",
        ));
    }
    None
}

pub(super) fn validate_file_parts(
    parts: &PathParts,
    side: EditSide,
) -> Option<ValidationError> {
    if let Some(err) = validate_file_parts_multi(parts, side) {
        return Some(err);
    }
    if parts.stem.trim().is_empty() {
        return Some(ValidationError::new(
            side,
            ErrorField::Stem,
            "name を入力してください",
        ));
    }
    None
}

pub(super) fn common_dir_of_paths(paths: &[String]) -> Option<String> {
    let mut seg_lists: Vec<Vec<String>> = Vec::new();
    let mut is_win = false;
    for path in paths {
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
        Some(format!("{}\\", shared.join("\\")))
    } else {
        Some(format!("/{}/", shared.join("/")))
    }
}

pub(super) fn multi_card_sub_label(paths: &[String]) -> String {
    let Some(common) = common_dir_of_paths(paths) else {
        return "複数の dir".to_string();
    };
    let norm_common = normalize_path(&common);
    let all_same_parent = paths.iter().all(|p| {
        parent_dir_of(p, false)
            .is_some_and(|par| normalize_path(&par) == norm_common)
    });
    if all_same_parent {
        common
    } else {
        format!("{common}...")
    }
}

pub(super) fn serial_width(count: usize) -> usize {
    count.max(1).to_string().len().max(2)
}

pub(super) fn default_serial_sep(stems: &[String]) -> SerialSep {
    if stems
        .iter()
        .any(|s| s.bytes().last().is_some_and(|b| b.is_ascii_digit()))
    {
        SerialSep::Underscore
    } else {
        SerialSep::None
    }
}

pub(super) fn format_multi_serial_stem(
    base_stem: &str,
    active_count: usize,
    sep: SerialSep,
) -> String {
    let width = serial_width(active_count);
    let sep_str = sep.as_str();
    format!("{base_stem}{sep_str}{:0width$}", 1)
}

pub(super) fn display_basename(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return "(未入力)".to_string();
    }
    let segs = split_segments(trimmed);
    segs.last().copied().unwrap_or(trimmed).to_string()
}

pub(super) fn display_parent(path: &str, dir_only: bool) -> String {
    if dir_only {
        return path.trim().to_string();
    }
    parent_dir_of(path, false).unwrap_or_default()
}

pub(super) fn strip_line_breaks(raw: &str) -> String {
    if !raw.contains(['\r', '\n']) {
        return raw.to_string();
    }
    raw.chars().filter(|&c| c != '\r' && c != '\n').collect()
}

fn norm_dir_char(ch: char) -> char {
    if ch == '\\' {
        '/'
    } else {
        ch
    }
}

fn normalize_dir_token(raw: &str) -> String {
    raw.chars()
        .flat_map(|ch| norm_dir_char(ch).to_lowercase())
        .collect()
}

pub(super) fn relative_dirs_for_drv(
    env: &dyn PathEnv,
    drv: &str,
) -> Vec<String> {
    let trimmed = drv.trim();
    if trimmed.is_empty() || !is_absolute_path(trimmed) {
        return Vec::new();
    }
    let is_win = has_windows_drive_prefix(trimmed);
    let sep = if is_win { '\\' } else { '/' };
    let drv_norm = normalize_path(trimmed);
    let prefix = if drv_norm.ends_with(['/', '\\']) {
        drv_norm.clone()
    } else {
        format!("{drv_norm}{sep}")
    };
    let drv_slice = if is_win { &trimmed[2..] } else { trimmed };
    let drv_segs = split_segments(drv_slice).len();
    let sep_str = sep.to_string();
    let mut out = Vec::new();
    for raw_dir in env.existing_dirs() {
        let cand_norm = normalize_path(&raw_dir);
        if cand_norm == drv_norm || !cand_norm.starts_with(&prefix) {
            continue;
        }
        let raw_trimmed = raw_dir.trim();
        let cand_slice = if is_win {
            &raw_trimmed[2..]
        } else {
            raw_trimmed
        };
        let segs = split_segments(cand_slice);
        if segs.len() <= drv_segs {
            continue;
        }
        out.push(format!("{}{sep}", segs[drv_segs..].join(&sep_str)));
    }
    out.sort();
    out.dedup();
    out
}

pub(super) fn filter_dir_candidates(
    candidates: &[String],
    query: &str,
) -> Vec<String> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(normalize_dir_token)
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return candidates.to_vec();
    }
    let first = &tokens[0];
    let mut scored: Vec<(u8, u8, usize, &str)> = candidates
        .iter()
        .filter_map(|cand| {
            let norm = normalize_dir_token(cand);
            if !tokens.iter().all(|t| norm.contains(t.as_str())) {
                return None;
            }
            let prefix_rank = u8::from(!norm.starts_with(first.as_str()));
            let last_seg = norm
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(&norm);
            let seg_rank = u8::from(!last_seg.contains(first.as_str()));
            Some((prefix_rank, seg_rank, cand.chars().count(), cand.as_str()))
        })
        .collect();
    scored.sort_by(|a, b| a.cmp(b));
    scored
        .into_iter()
        .map(|(_, _, _, s)| s.to_string())
        .collect()
}

fn merge_byte_ranges(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_by_key(|&(start, end)| (start, end));
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

pub(super) fn highlight_dir_markup(candidate: &str, query: &str) -> String {
    let tokens: Vec<Vec<char>> = query
        .split_whitespace()
        .map(|t| normalize_dir_token(t).chars().collect::<Vec<char>>())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return glib::markup_escape_text(candidate).to_string();
    }
    let mut norm_chars = Vec::new();
    let mut orig_ranges = Vec::new();
    for (byte_idx, ch) in candidate.char_indices() {
        let range = (byte_idx, byte_idx + ch.len_utf8());
        for low in norm_dir_char(ch).to_lowercase() {
            norm_chars.push(low);
            orig_ranges.push(range);
        }
    }
    let mut ranges = Vec::new();
    for tok in &tokens {
        if tok.len() > norm_chars.len() {
            continue;
        }
        for i in 0..=(norm_chars.len() - tok.len()) {
            if norm_chars[i..i + tok.len()] == tok[..] {
                let start = orig_ranges[i].0;
                let end = orig_ranges[i + tok.len() - 1].1;
                ranges.push((start, end));
            }
        }
    }
    let merged = merge_byte_ranges(ranges);
    let mut out = String::new();
    let mut cursor = 0;
    for (start, end) in merged {
        if cursor < start {
            let plain = glib::markup_escape_text(&candidate[cursor..start]);
            out.push_str(plain.as_str());
        }
        let hit = glib::markup_escape_text(&candidate[start..end]);
        out.push_str("<b><span foreground=\"#99c1f1\">");
        out.push_str(hit.as_str());
        out.push_str("</span></b>");
        cursor = end;
    }
    if cursor < candidate.len() {
        let tail = glib::markup_escape_text(&candidate[cursor..]);
        out.push_str(tail.as_str());
    }
    out
}

pub(super) fn apply_relocate_tags_to_parts(
    base: &PathParts,
    tags: &[TypedTag],
    mounts: &[String],
) -> PathParts {
    let mut parts = base.clone();
    let order = [
        SType::Path,
        SType::Parentdir,
        SType::Filename,
        SType::Stem,
        SType::Extension,
    ];
    for stype in order {
        let ty = TagType::Base(stype);
        for tag in tags.iter().filter(|t| t.tag_type() == ty) {
            let val = tag.label.as_str();
            match stype {
                SType::Path => {
                    parts = split_path_with_mounts(&val, false, mounts);
                }
                SType::Parentdir => {
                    let parent = split_path_with_mounts(&val, true, mounts);
                    parts.drv = parent.drv;
                    parts.dir = parent.dir;
                    parts.windows_sep = parent.windows_sep;
                }
                SType::Filename => {
                    let (stem, ext) = split_filename(&val);
                    parts.stem = stem;
                    parts.ext = if ext.is_empty() {
                        String::new()
                    } else {
                        format_ext_on_commit(&ext)
                    };
                }
                SType::Stem => {
                    parts.stem = val;
                }
                SType::Extension => {
                    parts.ext = if val.is_empty() {
                        String::new()
                    } else {
                        format_ext_on_commit(&val)
                    };
                }
                _ => {}
            }
        }
    }
    parts
}
