use std::path::PathBuf;

use super::{App, Outcome, HISTORY_TAIL};
use crate::model::drafts::DraftStore;
use crate::model::favorites::FavoritesStore;
use crate::model::history::HistoryStore;
use crate::model::query::{validate, QueryBar, STAR_QUERY};
use crate::model::ui_prefs::UiPrefsStore;
use crate::ui::dialogs::{edit_settings, first_run};

pub(super) struct Startup {
    pub(super) favorites: FavoritesStore,
    pub(super) query: QueryBar,
    pub(super) ui_prefs: UiPrefsStore,
    pub(super) drafts: DraftStore,
    pub(super) problems: Vec<String>,
}

struct Stores {
    favorites: FavoritesStore,
    history: HistoryStore,
    ui_prefs: UiPrefsStore,
    drafts: DraftStore,
}

fn or_note<T>(
    result: Result<T, String>,
    fallback: impl FnOnce() -> T,
    problems: &mut Vec<String>,
) -> T {
    let error = match result {
        Ok(value) => return value,
        Err(error) => error,
    };
    problems.push(error);
    fallback()
}

fn ttfm_home() -> Result<PathBuf, String> {
    ttfm::get_ttfm_home()
        .map_err(|error| format!("TTFM Home を特定できません: {error}"))
}

fn open_stores(home: PathBuf, problems: &mut Vec<String>) -> Stores {
    let favorites = FavoritesStore::load(home.clone());
    let favorites = or_note(favorites, FavoritesStore::detached, problems);
    let history = HistoryStore::open_tail(home.clone(), HISTORY_TAIL);
    let history = or_note(history, HistoryStore::default, problems);
    let drafts = DraftStore::new(home.clone());
    let ui_prefs = UiPrefsStore::load(home);
    let ui_prefs = or_note(ui_prefs, UiPrefsStore::detached, problems);
    Stores {
        favorites,
        history,
        ui_prefs,
        drafts,
    }
}

fn detached_stores(error: String, problems: &mut Vec<String>) -> Stores {
    problems.push(error);
    Stores {
        favorites: FavoritesStore::detached(),
        history: HistoryStore::default(),
        ui_prefs: UiPrefsStore::detached(),
        drafts: DraftStore::detached(),
    }
}

pub(super) fn startup() -> Startup {
    startup_in(ttfm_home())
}

pub(super) fn startup_in(home: Result<PathBuf, String>) -> Startup {
    let mut problems = Vec::new();
    let stores = match home {
        Ok(home) => open_stores(home, &mut problems),
        Err(error) => detached_stores(error, &mut problems),
    };
    let mut favorites = stores.favorites;
    let mut ui_prefs = stores.ui_prefs;
    let active_set =
        favorites.clamp_active_pin_set(ui_prefs.data.active_pin_set);
    ui_prefs.data.active_pin_set = active_set;
    let initial = match validate(favorites.home_query()) {
        Ok(_) => favorites.home_query(),
        Err(error) => {
            problems.push(format!("ホームのクエリが不正です: {error}"));
            STAR_QUERY
        }
    };
    let query = QueryBar::with_history(stores.history, initial);
    let fallback = || QueryBar::new(initial);
    let mut query = or_note(query, fallback, &mut problems);
    if let Some(warning) = query.take_history_warning() {
        problems.push(warning);
    }
    Startup {
        favorites,
        query,
        ui_prefs,
        drafts: stores.drafts,
        problems,
    }
}

impl App {
    pub(super) fn open_settings(&mut self) -> Outcome {
        let fixed = [STAR_QUERY, "item_kind:file", &self.query.committed]
            .map(String::from);
        let entries = self.favorites.entries.iter();
        let favorites = entries.map(|entry| entry.query.clone());
        let mut queries: Vec<String> = Vec::new();
        for query in fixed.into_iter().chain(favorites) {
            if !queries.contains(&query) {
                queries.push(query);
            }
        }
        if edit_settings(&self.modal, &mut self.settings, &queries)? {
            let show = self.settings.show_left_pane_headers;
            if let Err(error) = self.ui_prefs.set_show_headers(show) {
                let prev = self.ui_prefs.data.show_headers;
                self.settings.show_left_pane_headers = prev;
                return Err(error);
            }
            let keep = self.settings.keep_zero_rank_stage;
            if let Err(error) = self.ui_prefs.set_keep_zero_rank_stage(keep) {
                let prev = self.ui_prefs.data.keep_zero_rank_stage;
                self.settings.keep_zero_rank_stage = prev;
                return Err(error);
            }
            let preview = self.settings.focus_preview_enabled.clone();
            if let Err(error) = self.ui_prefs.set_focus_preview_enabled(preview)
            {
                let prev = self.ui_prefs.data.focus_preview_enabled.clone();
                self.settings.focus_preview_enabled = prev;
                return Err(error);
            }
            self.left_pane.set_show_headers(show);
            self.staged.set_keep_zero_rank(keep);
            self.note("設定を保存しました");
        }
        Ok(())
    }

    pub(super) fn open_first_run(&mut self) -> Outcome {
        let Some(dirs) = first_run(&self.modal) else {
            return Ok(());
        };
        if dirs.is_empty() {
            return Err("インデックス対象を選択してください".into());
        }
        self.note(format!(
            "初回インデックスを作成します ({} 箇所)",
            dirs.len()
        ));
        self.settings.index_dirs = dirs;
        Ok(())
    }
}
