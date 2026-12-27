use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::edit::confirm::{
    ConfirmPrompt, ConfirmSummary, ConflictChoice, HardlinkChoice,
    IncludeDirChoice, NonEmptyDirChoice, ReplaceChoice, TargetConflict,
};
use ttfm::edit::FsMove;
use ttfm::itemfile::PlannedVilla;
use ttfm::types::{ItemId, Label};
use ttfm::TagType;

use super::overlay::Modal;
use crate::model::preview::PreviewKind;
use crate::model::query::validate;
use crate::model::ui_prefs::focus_preview_enabled_in;

pub struct Prompt<'a>(pub &'a Modal);

impl ConfirmPrompt for Prompt<'_> {
    fn ask_confirmation(&mut self, summary: &ConfirmSummary) -> Result<bool> {
        let text = summary.to_string();
        let answer = self.0.ask_text("TTFM 操作の確認", &text, &["実行"]);
        Ok(answer.is_some())
    }

    fn ask_replace_resolution(
        &mut self,
        _item: &ItemId,
        tag_type: &TagType,
        candidates: &[Label],
    ) -> Result<ReplaceChoice> {
        let title = format!("'{tag_type}' に設定する値");
        let for_all =
            gtk::CheckButton::with_label("以降のアイテムにも同じ値を適用する");
        let labels: Vec<String> =
            candidates.iter().map(|label| label.as_str()).collect();
        let chosen = self.0.ask(&title, &for_all, &labels);
        let index = chosen.ok_or_else(|| anyhow!("キャンセルしました"))?;
        Ok(ReplaceChoice {
            label: candidates[index].clone(),
            for_all: for_all.is_active(),
        })
    }

    fn ask_conflict_resolution(
        &mut self,
        _item: &ItemId,
        target: &Path,
        conflict: TargetConflict,
    ) -> Result<ConflictChoice> {
        let choices = [
            ("スキップ", ConflictChoice::Skip),
            ("連番を付ける", ConflictChoice::Serial),
            ("すべてスキップ", ConflictChoice::SkipAll),
            ("すべて連番", ConflictChoice::SerialAll),
        ];
        let text = format!("{}: {conflict}", target.display());
        let labels = choices.map(|(label, _)| label);
        let chosen = self.0.ask_text("移動先の衝突", &text, &labels);
        Ok(chosen.map_or(ConflictChoice::Abort, |index| choices[index].1))
    }

    fn ask_hardlink_resolution(
        &mut self,
        _item: &ItemId,
        moves: &[FsMove],
    ) -> Result<HardlinkChoice> {
        let choices = [
            ("すべて移動", HardlinkChoice::All),
            ("スキップ", HardlinkChoice::Skip),
            ("以降もすべて移動", HardlinkChoice::AllForSubsequent),
            ("以降もすべてスキップ", HardlinkChoice::SkipAll),
        ];
        let paths: Vec<String> =
            moves.iter().map(|m| m.from.display().to_string()).collect();
        let labels = choices.each_ref().map(|(label, _)| *label);
        let text = paths.join("\n");
        let chosen = self.0.ask_text("ハードリンクの扱い", &text, &labels);
        let [all, skip, all_after, skip_all] = choices.map(|(_, c)| c);
        Ok(match chosen {
            Some(0) => all,
            Some(1) => skip,
            Some(2) => all_after,
            Some(3) => skip_all,
            _ => HardlinkChoice::Abort,
        })
    }

    fn ask_mkdir_confirmation(&mut self, dir: &Path) -> Result<bool> {
        let text = format!("{} を作成しますか？", dir.display());
        let answer = self.0.ask_text("ディレクトリの作成", &text, &["作成"]);
        Ok(answer.is_some())
    }

    fn ask_index_confirmation(&mut self, dir: &Path) -> Result<bool> {
        let text = format!(
            "{} はインデックス対象外です。インデックスに追加しますか？",
            dir.display()
        );
        let answer =
            self.0
                .ask_text("インデックス外のディレクトリ", &text, &["追加"]);
        Ok(answer.is_some())
    }

    fn ask_villa_confirmation(&mut self, villa: &PlannedVilla) -> Result<bool> {
        let name = villa.path.file_name().unwrap_or_default();
        let root_villa = villa.drive_root.join(name);
        let text = if villa.fallback_from_root {
            format!(
                "警告: {} に Villa を作成できないため {} を使用します。\n\
                 TTFM Villa を作成しますか？",
                root_villa.display(),
                villa.path.display()
            )
        } else {
            format!(
                "{} に別ドライブ用の TTFM Villa を作成しますか？",
                villa.path.display()
            )
        };
        let answer = self.0.ask_text("TTFM Villa の作成", &text, &["作成"]);
        Ok(answer.is_some())
    }

    fn ask_non_empty_dir_delete(
        &mut self,
        _item: &ItemId,
        dir: &Path,
        file_count: usize,
    ) -> Result<NonEmptyDirChoice> {
        let text = format!(
            "{} にはインデックス済みファイルが {} 件あります。",
            dir.display(),
            file_count
        );
        let choices =
            ["ディレクトリごと削除", "配下を Itemfile へ移動して削除"];
        let answer =
            self.0
                .ask_text("中身のあるディレクトリの削除", &text, &choices);
        Ok(match answer {
            Some(0) => NonEmptyDirChoice::DeleteAll,
            Some(1) => NonEmptyDirChoice::HouseFilesAndDeleteDir,
            _ => NonEmptyDirChoice::Cancel,
        })
    }

    fn ask_include_dir(
        &mut self,
        dirs: &[PathBuf],
    ) -> Result<IncludeDirChoice> {
        let text = dirs
            .iter()
            .map(|d| d.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let choices = ["配下ごとコピー", "ディレクトリ外のファイルのみコピー"];
        let answer =
            self.0.ask_text("ディレクトリのコピー方法", &text, &choices);
        Ok(match answer {
            Some(0) => IncludeDirChoice::Recursive,
            Some(1) => IncludeDirChoice::Files,
            _ => IncludeDirChoice::Cancel,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub index_dirs: Vec<String>,
    pub plugins: Vec<(String, bool)>,
    pub initial_query: String,
    pub show_left_pane_headers: bool,
    pub keep_zero_rank_stage: bool,
    pub focus_preview_enabled: BTreeMap<String, bool>,
}

impl Default for Settings {
    fn default() -> Self {
        let plugins = [("exif", true), ("id3", true), ("pdf-text", false)];
        Self {
            index_dirs: vec!["/home".to_string()],
            plugins: plugins.map(|(name, on)| (name.to_string(), on)).into(),
            initial_query: "*:*".to_string(),
            show_left_pane_headers: true,
            keep_zero_rank_stage: false,
            focus_preview_enabled: BTreeMap::new(),
        }
    }
}

fn section(form: &gtk::Box, title: &str) {
    let label = gtk::Label::new(Some(title));
    label.set_halign(gtk::Align::Start);
    label.add_css_class("heading");
    form.append(&label);
}

fn checks(
    form: &gtk::Box,
    entries: &[(String, bool)],
) -> Vec<gtk::CheckButton> {
    let build = |(label, active): &(String, bool)| {
        let check = gtk::CheckButton::with_label(label);
        check.set_active(*active);
        form.append(&check);
        check
    };
    entries.iter().map(build).collect()
}

fn dir_row(dirs: &gtk::Box, dir: &str) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let label = gtk::Label::new(Some(dir));
    label.set_hexpand(true);
    label.set_halign(gtk::Align::Start);
    row.append(&label);
    let remove = gtk::Button::with_label("削除");
    let (list, removed) = (dirs.downgrade(), row.downgrade());
    remove.connect_clicked(move |_| {
        if let (Some(list), Some(removed)) = (list.upgrade(), removed.upgrade())
        {
            list.remove(&removed);
        }
    });
    row.append(&remove);
    dirs.append(&row);
}

fn dir_texts(dirs: &gtk::Box) -> Vec<String> {
    let mut texts = Vec::new();
    let mut row = dirs.first_child();
    while let Some(current) = row {
        let label = current.first_child().and_downcast::<gtk::Label>();
        texts.extend(label.map(|label| label.text().to_string()));
        row = current.next_sibling();
    }
    texts
}

fn dir_list(form: &gtk::Box, initial: &[String]) -> gtk::Box {
    let dirs = gtk::Box::new(gtk::Orientation::Vertical, 4);
    initial.iter().for_each(|dir| dir_row(&dirs, dir));
    form.append(&dirs);
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("追加するディレクトリのパス (Enter)"));
    let list = dirs.downgrade();
    entry.connect_activate(move |entry| {
        let Some(list) = list.upgrade() else {
            return;
        };
        let dir = entry.text().trim().to_string();
        if !dir.is_empty() && !dir_texts(&list).contains(&dir) {
            dir_row(&list, &dir);
        }
        entry.set_text("");
    });
    form.append(&entry);
    dirs
}

pub fn edit_settings(
    modal: &Modal,
    settings: &mut Settings,
    queries: &[String],
) -> Result<bool, String> {
    let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
    form.append(&gtk::Label::new(Some("保存先: ~/.ttfm/selector.toml")));
    section(&form, "インデックス対象ディレクトリ");
    let dirs = dir_list(&form, &settings.index_dirs);
    section(&form, "プラグイン (~/.ttfm/ttfm.toml)");
    let plugins = checks(&form, &settings.plugins);
    section(&form, "左ペイン");
    let headers = gtk::CheckButton::with_label("エリアヘッダを表示");
    headers.set_widget_name("settings-left-pane-headers");
    headers.set_active(settings.show_left_pane_headers);
    form.append(&headers);
    section(&form, "下ペイン");
    let keep_zero =
        gtk::CheckButton::with_label("ランク 0 になっても履歴を残す");
    keep_zero.set_widget_name("settings-keep-zero-rank-stage");
    keep_zero.set_active(settings.keep_zero_rank_stage);
    form.append(&keep_zero);
    section(&form, "フォーカスカード プレビュー");
    let mut preview_checks = Vec::new();
    for kind in PreviewKind::ALL {
        let check = gtk::CheckButton::with_label(kind.setting_label());
        check.set_widget_name(&format!("settings-preview-{}", kind.key()));
        check.set_active(focus_preview_enabled_in(
            &settings.focus_preview_enabled,
            kind,
        ));
        form.append(&check);
        preview_checks.push((kind, check));
    }
    section(&form, "起動時の初期クエリ");
    let query = gtk::Entry::new();
    query.set_text(&settings.initial_query);
    form.append(&query);
    let choices = gtk::FlowBox::new();
    choices.set_selection_mode(gtk::SelectionMode::None);
    for choice in queries {
        let pick = gtk::Button::with_label(choice);
        let (entry, text) = (query.clone(), choice.clone());
        pick.connect_clicked(move |_| entry.set_text(&text));
        choices.append(&pick);
    }
    form.append(&choices);
    let saved = modal.ask("Selector 設定", &form, &["保存".to_string()]);
    if saved.is_none() {
        return Ok(false);
    }
    validate(&query.text())
        .map_err(|error| format!("初期クエリが不正です: {error}"))?;
    settings.index_dirs = dir_texts(&dirs);
    settings.initial_query = query.text().to_string();
    settings.show_left_pane_headers = headers.is_active();
    settings.keep_zero_rank_stage = keep_zero.is_active();
    for (kind, check) in preview_checks {
        settings
            .focus_preview_enabled
            .insert(kind.key().to_string(), check.is_active());
    }
    for (plugin, check) in settings.plugins.iter_mut().zip(plugins) {
        plugin.1 = check.is_active();
    }
    Ok(true)
}

pub fn first_run(modal: &Modal) -> Option<Vec<String>> {
    let targets = [
        ("PC 全体", "/", true),
        ("ホームディレクトリ", "/home", false),
        ("外部ドライブ", "/mnt/data", false),
    ];
    let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
    form.append(&gtk::Label::new(Some(
        "インデックスを作成する場所を選択してください",
    )));
    let entries =
        targets.map(|(label, path, on)| (format!("{label} ({path})"), on));
    let checked = checks(&form, &entries);
    modal.ask("初回セットアップ", &form, &["作成".to_string()])?;
    let chosen = targets.iter().zip(checked);
    let dirs = chosen.filter(|(_, check)| check.is_active());
    Some(dirs.map(|(target, _)| target.1.to_string()).collect())
}
