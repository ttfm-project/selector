use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, gio};
use ttfm::types::SType;
use ttfm::{Item, ItemKind};

use super::tags::{is_dir, item_path, tag_value};
pub use super::ui_prefs::OpenAppPref;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedOpenApp {
    BuiltinEditor,
    OsDefault,
    DesktopApp(String),
    Command(String),
}

#[derive(Clone, Debug)]
pub struct OpenAppCandidate {
    /// Override preference written to `ui.toml` (`None` clears override).
    pub pref: Option<OpenAppPref>,
    /// Concrete target used when clicking the row once or matching default.
    pub resolved: ResolvedOpenApp,
    pub label: String,
    pub detail: Option<String>,
    pub gicon: Option<gio::Icon>,
    pub fallback_icon: &'static str,
}

const KNOWN_GUI_EDITORS: [(&str, &str); 8] = [
    ("code", "VS Code"),
    ("gnome-text-editor", "Text Editor"),
    ("gedit", "gedit"),
    ("kate", "Kate"),
    ("mousepad", "Mousepad"),
    ("xed", "Xed"),
    ("subl", "Sublime Text"),
    ("gvim", "GVim"),
];

pub const SELECTOR_APP_NAME: &str = "Selector";
pub const EXTERNAL_APP_FALLBACK_ICON: &str = "application-x-addon-symbolic";

fn is_itemfile(item: &Item) -> bool {
    tag_value(item, SType::Itemfile).is_some()
}

fn is_binary_itemfile(item: &Item) -> bool {
    tag_value(item, SType::ItemfileType).is_some_and(|v| v == "binary")
}

/// Return the Selector override key in `ui.toml` for `item`, if applicable.
pub fn open_app_key_for(item: &Item) -> Option<String> {
    match item.item_kind {
        ItemKind::Item => Some("item".to_string()),
        ItemKind::File if is_itemfile(item) => {
            if is_binary_itemfile(item) {
                Some("itemfile_binary".to_string())
            } else {
                Some("itemfile".to_string())
            }
        }
        ItemKind::File if !is_dir(item) => {
            let ext = item_path(item)
                .and_then(|p| {
                    p.extension().map(|e| e.to_string_lossy().into_owned())
                })
                .filter(|e| !e.is_empty());
            match ext {
                Some(ext) => Some(ext.to_ascii_lowercase()),
                None => Some("file".to_string()),
            }
        }
        _ => None,
    }
}

/// Resolve the default open/edit action for `item` given user overrides.
pub fn resolve_open_app(
    overrides: &BTreeMap<String, OpenAppPref>,
    item: &Item,
    can_inline_edit: bool,
) -> ResolvedOpenApp {
    if let Some(key) = open_app_key_for(item) {
        if let Some(pref) = overrides.get(&key) {
            return match pref {
                OpenAppPref::BuiltinEditor if can_inline_edit => {
                    ResolvedOpenApp::BuiltinEditor
                }
                OpenAppPref::BuiltinEditor | OpenAppPref::OsDefault => {
                    ResolvedOpenApp::OsDefault
                }
                OpenAppPref::DesktopApp(id) => {
                    ResolvedOpenApp::DesktopApp(id.clone())
                }
                OpenAppPref::Command(cmd) => {
                    ResolvedOpenApp::Command(cmd.clone())
                }
            };
        }
    }
    if can_inline_edit {
        ResolvedOpenApp::BuiltinEditor
    } else {
        ResolvedOpenApp::OsDefault
    }
}

/// Return the primary split-button label for `resolved`.
pub fn split_button_label(resolved: &ResolvedOpenApp) -> &'static str {
    match resolved {
        ResolvedOpenApp::BuiltinEditor => "編集",
        _ => "開く",
    }
}

/// Return the leading symbolic icon name for the primary split button.
pub fn split_button_icon(resolved: &ResolvedOpenApp) -> &'static str {
    match resolved {
        ResolvedOpenApp::BuiltinEditor => "document-edit-symbolic",
        _ => "document-open-symbolic",
    }
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn parse_env_editor_cmd(var: &str) -> Option<String> {
    let raw = std::env::var(var).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(target_os = "linux")]
fn discover_os_default_icon(item: &Item) -> Option<gio::Icon> {
    let path = item_path(item)?;
    let (content_type, _) = gio::content_type_guess(Some(&path), &[]);
    gio::AppInfo::default_for_type(&content_type, false).and_then(|a| a.icon())
}

#[cfg(not(target_os = "linux"))]
fn discover_os_default_icon(_item: &Item) -> Option<gio::Icon> {
    None
}

#[cfg(target_os = "linux")]
fn discover_command_icon(cmd: &str) -> Option<gio::Icon> {
    let bin = cmd.split_whitespace().next()?;
    let want = Path::new(bin).file_name()?.to_str()?;
    gio::AppInfo::all()
        .into_iter()
        .find(|info| {
            info.executable()
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|exec| exec == want)
        })
        .and_then(|info| info.icon())
}

#[cfg(not(target_os = "linux"))]
fn discover_command_icon(_cmd: &str) -> Option<gio::Icon> {
    None
}

#[cfg(target_os = "linux")]
fn discover_os_associated_apps(
    item: &Item,
) -> (Vec<OpenAppCandidate>, HashSet<String>, HashSet<String>) {
    if is_itemfile(item)
        && tag_value(item, SType::ItemfileType).is_some_and(|v| v == "gztext")
    {
        return (Vec::new(), HashSet::new(), HashSet::new());
    }
    let Some(path) = item_path(item) else {
        return (Vec::new(), HashSet::new(), HashSet::new());
    };
    let (content_type, _) = gio::content_type_guess(Some(&path), &[]);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut seen_bins = HashSet::new();
    let mut seen_labels = HashSet::new();
    for info in gio::AppInfo::all_for_type(&content_type) {
        let Some(id) = info.id().map(|s| s.to_string()) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let label = info.display_name().to_string();
        if let Some(exec_name) = info
            .executable()
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
        {
            seen_bins.insert(exec_name.to_ascii_lowercase());
        }
        seen_labels.insert(label.to_ascii_lowercase());
        out.push(OpenAppCandidate {
            pref: Some(OpenAppPref::DesktopApp(id.clone())),
            resolved: ResolvedOpenApp::DesktopApp(id),
            label,
            detail: Some("OS 関連付け".to_string()),
            gicon: info.icon(),
            fallback_icon: EXTERNAL_APP_FALLBACK_ICON,
        });
    }
    (out, seen_bins, seen_labels)
}

#[cfg(not(target_os = "linux"))]
fn discover_os_associated_apps(
    _item: &Item,
) -> (Vec<OpenAppCandidate>, HashSet<String>, HashSet<String>) {
    (Vec::new(), HashSet::new(), HashSet::new())
}

fn should_skip_known_editor(
    bin: &str,
    name: &str,
    seen_cmds: &HashSet<String>,
    seen_bins: &HashSet<String>,
    seen_labels: &HashSet<String>,
) -> bool {
    seen_cmds.contains(bin)
        || seen_bins.contains(&bin.to_ascii_lowercase())
        || seen_labels.contains(&name.to_ascii_lowercase())
}

/// Discover OS template icon for `path` when supported on this platform.
#[cfg(target_os = "linux")]
pub fn template_icon(path: &Path) -> Option<gio::Icon> {
    let (content_type, _) = gio::content_type_guess(Some(path), &[]);
    Some(gio::content_type_get_icon(&content_type))
}

/// Discover OS template icon for `path` when supported on this platform.
#[cfg(not(target_os = "linux"))]
pub fn template_icon(_path: &Path) -> Option<gio::Icon> {
    None
}

/// Build a `gtk::Image` from `gicon` if resolvable in the icon theme, else fallback.
pub fn resolve_gicon_image(
    gicon: Option<&gio::Icon>,
    fallback_theme: &str,
    px: i32,
) -> gtk::Image {
    let usable = gicon.filter(|icon| {
        gdk::Display::default()
            .map(|d| gtk::IconTheme::for_display(&d))
            .is_some_and(|theme| theme.has_gicon(*icon))
    });
    let img = match usable {
        Some(icon) => gtk::Image::from_gicon(icon),
        None => gtk::Image::from_icon_name(fallback_theme),
    };
    img.set_pixel_size(px);
    img
}

/// Discover available open/edit targets for `item`.
pub fn discover_open_apps(
    item: &Item,
    can_inline_edit: bool,
) -> Vec<OpenAppCandidate> {
    let mut out = Vec::new();
    if can_inline_edit {
        out.push(OpenAppCandidate {
            pref: None,
            resolved: ResolvedOpenApp::BuiltinEditor,
            label: SELECTOR_APP_NAME.to_string(),
            detail: Some("プレビュー内で編集".to_string()),
            gicon: None,
            fallback_icon: "document-edit-symbolic",
        });
    }
    let is_implicit_builtin = item.item_kind == ItemKind::Item
        || (is_itemfile(item) && !is_binary_itemfile(item));
    if !is_implicit_builtin {
        out.push(OpenAppCandidate {
            pref: can_inline_edit.then_some(OpenAppPref::OsDefault),
            resolved: ResolvedOpenApp::OsDefault,
            label: "OS 既定".to_string(),
            detail: Some("OS の既定アプリで開く".to_string()),
            gicon: discover_os_default_icon(item),
            fallback_icon: "document-open-symbolic",
        });
    }
    let (os_apps, seen_bins, seen_labels) = discover_os_associated_apps(item);
    out.extend(os_apps);

    let mut seen_cmds = HashSet::new();
    for var in ["VISUAL", "EDITOR"] {
        if let Some(cmd) = parse_env_editor_cmd(var) {
            if seen_cmds.insert(cmd.clone()) {
                let gicon = discover_command_icon(&cmd);
                out.push(OpenAppCandidate {
                    pref: Some(OpenAppPref::Command(cmd.clone())),
                    resolved: ResolvedOpenApp::Command(cmd.clone()),
                    label: cmd,
                    detail: Some(format!("${var}")),
                    gicon,
                    fallback_icon: EXTERNAL_APP_FALLBACK_ICON,
                });
            }
        }
    }
    for (bin, name) in KNOWN_GUI_EDITORS {
        if find_in_path(bin).is_some()
            && !should_skip_known_editor(
                bin,
                name,
                &seen_cmds,
                &seen_bins,
                &seen_labels,
            )
            && seen_cmds.insert(bin.to_string())
        {
            let gicon = discover_command_icon(bin);
            out.push(OpenAppCandidate {
                pref: Some(OpenAppPref::Command(bin.to_string())),
                resolved: ResolvedOpenApp::Command(bin.to_string()),
                label: name.to_string(),
                detail: Some(bin.to_string()),
                gicon,
                fallback_icon: EXTERNAL_APP_FALLBACK_ICON,
            });
        }
    }
    out
}

/// Launch `path` with the requested external application or OS default.
#[cfg(test)]
pub fn launch_external_app(
    path: &Path,
    target: &ResolvedOpenApp,
) -> Result<String, String> {
    Ok(format!("{} ({target:?})", path.display()))
}

/// Launch `path` with the requested external application or OS default.
#[cfg(not(test))]
pub fn launch_external_app(
    path: &Path,
    target: &ResolvedOpenApp,
) -> Result<String, String> {
    match target {
        ResolvedOpenApp::BuiltinEditor => {
            Err("内蔵エディタは外部起動対象ではありません".into())
        }
        ResolvedOpenApp::OsDefault => {
            let file = gio::File::for_path(path);
            let uri = file.uri();
            gio::AppInfo::launch_default_for_uri(
                uri.as_str(),
                None::<&gio::AppLaunchContext>,
            )
            .map_err(|e| format!("既定アプリで開けません: {e}"))?;
            Ok(format!("既定アプリで開きました: {}", path.display()))
        }
        ResolvedOpenApp::DesktopApp(id) => {
            let app = gio::AppInfo::all()
                .into_iter()
                .find(|info| info.id().as_deref() == Some(id.as_str()))
                .ok_or_else(|| format!("アプリが見つかりません: {id}"))?;
            let file = gio::File::for_path(path);
            app.launch(&[file], None::<&gio::AppLaunchContext>)
                .map_err(|e| format!("アプリを起動できません: {e}"))?;
            Ok(format!(
                "{} で開きました: {}",
                app.display_name(),
                path.display()
            ))
        }
        ResolvedOpenApp::Command(cmd) => {
            let tokens = parse_command_tokens(cmd)?;
            let prog = &tokens[0];
            let args = &tokens[1..];
            let safe_path = safe_command_path_arg(path);
            std::process::Command::new(prog)
                .args(args)
                .arg(safe_path.as_ref())
                .spawn()
                .map_err(|e| format!("コマンドを実行できません: {e}"))?;
            Ok(format!("{prog} で開きました: {}", path.display()))
        }
    }
}

fn parse_command_tokens(cmd: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = cmd.chars().peekable();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), c) => current.push(c),
            (Some('"'), '"') => quote = None,
            (Some('"'), '\\') => match chars.peek().copied() {
                Some(next @ ('"' | '\\')) => {
                    chars.next();
                    current.push(next);
                }
                _ => current.push('\\'),
            },
            (Some('"'), c) => current.push(c),
            (None, q @ ('\'' | '"')) => {
                in_token = true;
                quote = Some(q);
            }
            (None, '\\') => {
                in_token = true;
                let Some(next) = chars.next() else {
                    return Err("コマンド末尾のエスケープが未完了です".into());
                };
                current.push(next);
            }
            (None, c) if c.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            (None, c) => {
                in_token = true;
                current.push(c);
            }
            (Some(_), _) => unreachable!(),
        }
    }
    if quote.is_some() {
        return Err("コマンドの引用符が閉じられていません".into());
    }
    if in_token {
        tokens.push(current);
    }
    if tokens.is_empty() {
        return Err("コマンドが空です".into());
    }
    Ok(tokens)
}

fn safe_command_path_arg(path: &Path) -> std::borrow::Cow<'_, Path> {
    use std::borrow::Cow;
    #[cfg(unix)]
    let leading_dash = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().starts_with(b"-")
    };
    #[cfg(not(unix))]
    let leading_dash = path.to_str().is_some_and(|s| s.starts_with('-'));
    if path.is_relative() && leading_dash {
        Cow::Owned(Path::new(".").join(path))
    } else {
        Cow::Borrowed(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttfm::types::ItemId;
    use ttfm::{Origin, TypedTag};

    fn make_file(dir: &str, name: &str) -> Item {
        let mut item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        item.tags
            .push(TypedTag::new(SType::Parentdir, dir), Origin::Builtin);
        item.tags
            .push(TypedTag::new(SType::Filename, name), Origin::File);
        item
    }

    #[test]
    fn open_app_key_and_resolution_respect_kinds_and_overrides() {
        let mut overrides = BTreeMap::new();
        let md = make_file("/tmp", "README.MD");
        assert_eq!(open_app_key_for(&md).as_deref(), Some("md"));
        assert_eq!(
            resolve_open_app(&overrides, &md, true),
            ResolvedOpenApp::BuiltinEditor
        );
        assert_eq!(split_button_label(&ResolvedOpenApp::OsDefault), "開く");
        assert_eq!(
            split_button_icon(&ResolvedOpenApp::OsDefault),
            "document-open-symbolic"
        );
        assert_eq!(split_button_label(&ResolvedOpenApp::BuiltinEditor), "編集");
        assert_eq!(
            split_button_icon(&ResolvedOpenApp::BuiltinEditor),
            "document-edit-symbolic"
        );

        overrides.insert("md".into(), OpenAppPref::OsDefault);
        assert_eq!(
            resolve_open_app(&overrides, &md, true),
            ResolvedOpenApp::OsDefault
        );
        assert_eq!(
            resolve_open_app(&BTreeMap::new(), &md, false),
            ResolvedOpenApp::OsDefault
        );

        let item = Item::new_empty(ItemId::Stored(11), ItemKind::Item);
        assert_eq!(open_app_key_for(&item).as_deref(), Some("item"));
        assert_eq!(
            resolve_open_app(&BTreeMap::new(), &item, true),
            ResolvedOpenApp::BuiltinEditor
        );

        let mut bin = Item::new_empty(ItemId::Stored(12), ItemKind::File);
        bin.tags.push(
            TypedTag::new(SType::Itemfile, "/tmp/slot.bin"),
            Origin::Builtin,
        );
        bin.tags.push(
            TypedTag::new(SType::ItemfileType, "binary"),
            Origin::Builtin,
        );
        assert_eq!(open_app_key_for(&bin).as_deref(), Some("itemfile_binary"));
        assert_eq!(
            resolve_open_app(&BTreeMap::new(), &bin, false),
            ResolvedOpenApp::OsDefault
        );
    }

    #[test]
    fn discover_open_apps_uses_selector_name_and_non_edit_external_fallback() {
        let md = make_file("/tmp", "notes.md");
        let editable = discover_open_apps(&md, true);
        assert_eq!(editable[0].label, SELECTOR_APP_NAME);
        assert_eq!(editable[0].pref, None);
        assert_eq!(editable[0].resolved, ResolvedOpenApp::BuiltinEditor);
        assert_eq!(editable[0].fallback_icon, "document-edit-symbolic");
        assert_eq!(editable[1].label, "OS 既定");
        assert_eq!(editable[1].pref, Some(OpenAppPref::OsDefault));
        assert_eq!(editable[1].resolved, ResolvedOpenApp::OsDefault);
        assert!(editable
            .iter()
            .skip(2)
            .all(|c| c.fallback_icon == EXTERNAL_APP_FALLBACK_ICON));

        let ro = discover_open_apps(&md, false);
        assert!(!ro
            .iter()
            .any(|c| c.resolved == ResolvedOpenApp::BuiltinEditor));
        assert_eq!(ro[0].label, "OS 既定");
        assert_eq!(ro[0].pref, None);
    }

    #[test]
    fn known_editor_dedup_skips_matching_os_app_and_labels_stay_unique() {
        let mut seen_cmds = HashSet::new();
        seen_cmds.insert("code".to_string());
        let mut seen_bins = HashSet::new();
        seen_bins.insert("gedit".to_string());
        let mut seen_labels = HashSet::new();
        seen_labels.insert("text editor".to_string());

        assert!(should_skip_known_editor(
            "code",
            "VS Code",
            &seen_cmds,
            &seen_bins,
            &seen_labels
        ));
        assert!(should_skip_known_editor(
            "gedit",
            "gedit",
            &seen_cmds,
            &seen_bins,
            &seen_labels
        ));
        assert!(should_skip_known_editor(
            "gnome-text-editor",
            "Text Editor",
            &seen_cmds,
            &seen_bins,
            &seen_labels
        ));
        assert!(!should_skip_known_editor(
            "kate",
            "Kate",
            &seen_cmds,
            &seen_bins,
            &seen_labels
        ));

        let md = make_file("/tmp", "notes.md");
        let cands = discover_open_apps(&md, true);
        let mut seen = HashSet::new();
        for cand in &cands {
            let key = cand.label.to_ascii_lowercase();
            assert!(
                seen.insert(key),
                "duplicate open-app candidate label: {:?}",
                cands.iter().map(|c| &c.label).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn parse_command_tokens_and_safe_path_handle_quotes_and_leading_dash() {
        assert_eq!(
            parse_command_tokens(r#""/opt/My App/ed" --flag 'a b' c\ d"#)
                .unwrap(),
            vec!["/opt/My App/ed", "--flag", "a b", "c d"]
        );
        assert_eq!(
            parse_command_tokens(r#"ed "a\"b\\c""#).unwrap(),
            vec!["ed", "a\"b\\c"]
        );
        assert!(parse_command_tokens("   ").is_err());
        assert!(parse_command_tokens("ed \"unclosed").is_err());
        assert_eq!(
            safe_command_path_arg(Path::new("-note.txt")).as_ref(),
            Path::new("./-note.txt")
        );
        assert_eq!(
            safe_command_path_arg(Path::new("/tmp/-note.txt")).as_ref(),
            Path::new("/tmp/-note.txt")
        );
    }
}
