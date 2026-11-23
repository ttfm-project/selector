use std::path::PathBuf;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use relm4::{ComponentParts, ComponentSender, RelmApp, SimpleComponent};
use ttfm::edit::QueryType;
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, SearchOptions, SearchResponse, TagType, TypedTag};

use crate::model::db::{Db, PAGE_SIZE};
use crate::model::favorites::FavoritesStore;
use crate::model::history::HistoryStore;
use crate::model::pane_layout::{PaneArea, PaneSplit};
use crate::model::query::{
    blocks, delete_block, is_operator, normalized, validate, QueryBar,
    STAR_QUERY,
};
use crate::model::tags::{
    can_untag, definable_tag, definable_type, id_query, is_droppable,
    is_editable, item_path, item_title, open_query, parse_tag, tag_text,
};
use crate::model::ui_prefs::UiPrefsStore;
use crate::ui::bar::Bar;
use crate::ui::dialogs::{edit_settings, first_run, Prompt, Settings};
use crate::ui::dnd::{Origin, Payload, Zone};
use crate::ui::items::Items;
use crate::ui::left_pane::LeftPane;
use crate::ui::overlay::{Modal, Panel};
use crate::ui::side::{Side, SideTab, TagList};
use crate::ui::{style, Ctx};

pub type Outcome = Result<(), String>;

const HISTORY_TAIL: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub enum Staged {
    Item(ItemId, String),
    Tag(TypedTag),
    Type(TagType),
}

impl Staged {
    pub fn text(&self) -> String {
        match self {
            Self::Item(_, title) => title.clone(),
            Self::Tag(tag) => tag.to_string(),
            Self::Type(tag_type) => format!("{tag_type}:"),
        }
    }

    pub fn payload(&self, index: usize) -> Payload {
        let origin = Origin::Staged(index);
        match self {
            Self::Item(id, _) => Payload::StagedItem(index, *id),
            Self::Tag(tag) => Payload::Tag(tag.clone(), origin),
            Self::Type(tag_type) => Payload::Type(tag_type.clone(), origin),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    SetQuery(String),
    AppendQuery(String, String),
    ReplaceBlock(usize, String),
    DeleteBlock(usize),
    SelectBlock(usize, bool),
    WrapBlocks,
    ToggleRawMode,
    UpdateDraft(String),
    CommitDraft,
    SelectHistory(usize),
    ScrollHistory(isize, usize),
    ToggleFavorite(String),
    RegisterFavorite(String, Option<usize>),
    RemoveFavorite(usize),
    PinFavorite(usize, Option<usize>),
    UnpinFavorite(usize),
    RenameFavorite(usize, String),
    StartRenameFavorite(usize),
    SetQueryIcon(String, Option<String>),
    SetQuerySymbol(String, String),
    OpenIconPicker(usize),
    OpenHistoryIconPicker(String),
    SelectPinSet(usize),
    StepPinSet(isize),
    CreatePinSet,
    StartRenamePinSet,
    RenamePinSet(usize, String),
    OpenPinSetIconPicker,
    SetPinSetIcon(usize, Option<String>),
    SetPinSetSymbol(usize, String),
    DeletePinSet(usize),
    SetHome(String),
    TogglePaneFocus(PaneArea),
    SetLeftPaneSplit(PaneSplit),
    ToggleView,
    Reload,
    NextPage,
    ClickItem(ItemId),
    ClickBackground,
    SelectionChanged,
    FocusSelection,
    OpenFocused,
    DeleteFocused,
    DeleteSelected,
    ToggleTrash,
    Enter,
    Escape,
    CreateTag(TypedTag),
    MoreTags(TagList),
    SideAdd(String),
    RemoveTag(TypedTag),
    StagedClicked(usize),
    Dropped(Payload, Zone),
    FilesDropped(Vec<PathBuf>),
    OpenSettings,
    OpenFirstRun,
    Refresh,
}

pub struct App {
    pub(crate) db: Rc<Db>,
    pub(crate) window: gtk::ApplicationWindow,
    pub(crate) bar: Bar,
    pub(crate) list: Items,
    pub(crate) side: Side,
    pub(crate) left_pane: LeftPane,
    pub(crate) modal: Modal,
    status: gtk::Label,
    pub(crate) query: QueryBar,
    pub(crate) items: Vec<Item>,
    has_more: bool,
    pub(crate) focus: Vec<ItemId>,
    trash_mode: bool,
    list_view: bool,
    pub(crate) staged: Vec<Staged>,
    pub(crate) favorites: FavoritesStore,
    ui_prefs: UiPrefsStore,
    missing: Option<TypedTag>,
    tags_epoch: u64,
    settings: Settings,
}

struct Startup {
    favorites: FavoritesStore,
    query: QueryBar,
    ui_prefs: UiPrefsStore,
    problems: Vec<String>,
}

struct Stores {
    favorites: FavoritesStore,
    history: HistoryStore,
    ui_prefs: UiPrefsStore,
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
    let ui_prefs = UiPrefsStore::load(home);
    let ui_prefs = or_note(ui_prefs, UiPrefsStore::detached, problems);
    Stores {
        favorites,
        history,
        ui_prefs,
    }
}

fn detached_stores(error: String, problems: &mut Vec<String>) -> Stores {
    problems.push(error);
    Stores {
        favorites: FavoritesStore::detached(),
        history: HistoryStore::default(),
        ui_prefs: UiPrefsStore::detached(),
    }
}

fn startup() -> Startup {
    startup_in(ttfm_home())
}

fn startup_in(home: Result<PathBuf, String>) -> Startup {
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
    let query = or_note(query, fallback, &mut problems);
    Startup {
        favorites,
        query,
        ui_prefs,
        problems,
    }
}

fn commit_draft_into(bar: &mut QueryBar) -> Option<String> {
    let draft = bar.draft.clone();
    if normalized(&draft) == bar.committed {
        let committed = bar.committed.clone();
        bar.set_draft(&committed);
        return None;
    }
    Some(draft)
}

fn tag_in_query(token: &str) -> Option<TypedTag> {
    let tag = parse_tag(token)?;
    let tag = if tag.tag_type() == TagType::from(SType::TypedTag) {
        parse_tag(&tag.label.as_str())?
    } else {
        tag
    };
    is_droppable(&tag).then_some(tag)
}

impl App {
    pub(crate) fn note(&self, text: impl AsRef<str>) {
        self.status.set_text(text.as_ref());
    }

    fn page(&self, offset: usize, n: usize) -> Result<SearchResponse, String> {
        let options = SearchOptions {
            n: Some(n),
            offset: Some(offset),
            order: self.list.order(),
            ..Default::default()
        };
        let found = self.db.search(&self.query.committed, options);
        found.map_err(|error| format!("検索に失敗しました: {error}"))
    }

    fn search(&mut self, n: usize) -> Outcome {
        let response = self.page(0, n)?;
        self.items = response.results;
        self.has_more = response.has_more;
        self.list.set_items(&self.items, self.has_more);
        let items = &self.items;
        self.focus.retain(|id| items.iter().any(|i| i.id == *id));
        self.missing = self.missing_tag();
        Ok(())
    }

    pub(crate) fn reload(&mut self) -> Outcome {
        self.tags_epoch += 1;
        self.search(self.items.len().max(PAGE_SIZE))
    }

    fn next_page(&mut self) -> Outcome {
        if !self.has_more {
            return Ok(());
        }
        let response = self.page(self.items.len(), PAGE_SIZE)?;
        self.items.extend(response.results);
        self.has_more = response.has_more;
        self.list.set_items(&self.items, self.has_more);
        Ok(())
    }

    pub(crate) fn set_query(&mut self, text: &str) -> Outcome {
        if !self.query.submit(text)? {
            return Err("TTQL構文エラー: クエリを確認してください".into());
        }
        self.focus.clear();
        self.list.clear_selection();
        self.note(format!("クエリ実行: {}", self.query.committed));
        self.search(PAGE_SIZE)
    }

    fn commit_draft(&mut self) -> Outcome {
        match commit_draft_into(&mut self.query) {
            Some(draft) => self.set_query(&draft),
            None => Ok(()),
        }
    }

    pub(crate) fn append_query(&mut self, operand: String) -> Outcome {
        let next = self.query.appended(&[operand]);
        self.set_query(&next)
    }

    pub(crate) fn delete_block(&mut self, index: usize) -> Outcome {
        let next = self.query.edited(|tokens| delete_block(tokens, index));
        self.set_query(&next)
    }

    pub(crate) fn targets(&self) -> Vec<ItemId> {
        if self.focus.is_empty() {
            self.list.selected()
        } else {
            self.focus.clone()
        }
    }

    pub(crate) fn drag_targets(&self, item: ItemId) -> Vec<ItemId> {
        let selected = self.list.selected();
        if selected.contains(&item) {
            selected
        } else {
            vec![item]
        }
    }

    fn found(&self, ids: &[ItemId]) -> Vec<Item> {
        let known = |id: &ItemId| self.items.iter().find(|i| i.id == *id);
        ids.iter().filter_map(known).cloned().collect()
    }

    fn target_tags(&self, targets: &[ItemId]) -> Vec<(TypedTag, usize)> {
        let mut counted: Vec<(TypedTag, usize)> = Vec::new();
        for item in self.found(targets) {
            for entry in &item.tags.entries {
                let tag = &entry.typed_tag;
                match counted.iter_mut().find(|(known, _)| known == tag) {
                    Some((_, count)) => *count += 1,
                    None => counted.push((tag.clone(), 1)),
                }
            }
        }
        counted
    }

    fn missing_tag(&self) -> Option<TypedTag> {
        let is_known = |tag: &TypedTag| {
            let text = tag.to_string();
            let listed = self.items.iter().any(|item| {
                item.item_kind == ItemKind::Tag && item_title(item) == text
            });
            listed || self.db.knows_tag(tag)
        };
        blocks(&self.query.committed)
            .iter()
            .filter(|token| !is_operator(token))
            .filter_map(|token| tag_in_query(token))
            .find(|tag| !is_known(tag))
    }

    fn run_edit(
        &mut self,
        targets: &[ItemId],
        steps: &[(QueryType, String)],
    ) -> Outcome {
        if targets.is_empty() {
            return Err("対象のアイテムを選択してください".into());
        }
        let search = id_query(targets);
        let (mut changed, mut deleted) = (0, 0);
        for (query_type, edit) in steps {
            let mut prompt = Prompt(&self.modal);
            let edit = Some(edit.as_str());
            let response = self
                .db
                .edit(&search, edit, *query_type, &mut prompt)
                .map_err(|error| format!("編集に失敗しました: {error}"))?;
            changed += response.updated + response.fs_ops + response.deleted;
            deleted += response.deleted;
        }
        if changed == 0 {
            self.note("編集は適用されませんでした");
            return Ok(());
        }
        self.trash_mode &= deleted == 0;
        if deleted > 0 || self.focus.is_empty() {
            self.focus.clear();
            self.list.clear_selection();
        }
        self.note(format!("編集完了: {changed} 件 (うち削除 {deleted} 件)"));
        self.reload()?;
        self.drop_missing_staged_items()
    }

    fn drop_missing_staged_items(&mut self) -> Outcome {
        let staged = self.staged.iter().filter_map(|entry| match entry {
            Staged::Item(id, _) => Some(*id),
            _ => None,
        });
        let ids: Vec<ItemId> = staged.collect();
        if ids.is_empty() {
            return Ok(());
        }
        let found = self.db.items(&id_query(&ids));
        let found = found.map_err(|error| error.to_string())?;
        self.staged.retain(|entry| match entry {
            Staged::Item(id, _) => found.iter().any(|item| item.id == *id),
            _ => true,
        });
        Ok(())
    }

    pub(crate) fn edit_tags(
        &mut self,
        targets: &[ItemId],
        add: &[TypedTag],
        remove: &[TypedTag],
    ) -> Outcome {
        let joined = |tags: &[TypedTag]| {
            tags.iter().map(tag_text).collect::<Vec<_>>().join(" ")
        };
        let steps = [(QueryType::Tag, add), (QueryType::Untag, remove)];
        let steps: Vec<(QueryType, String)> = steps
            .into_iter()
            .filter(|(_, tags)| !tags.is_empty())
            .map(|(query_type, tags)| (query_type, joined(tags)))
            .collect();
        self.run_edit(targets, &steps)
    }

    pub(crate) fn attach(
        &mut self,
        targets: &[ItemId],
        tag: TypedTag,
    ) -> Outcome {
        if !is_editable(&tag.tag_type()) {
            return Err("システム管理タグは付与できません".into());
        }
        self.edit_tags(targets, &[tag], &[])
    }

    pub(crate) fn remove_tag(&mut self, tag: TypedTag) -> Outcome {
        if !can_untag(&tag.tag_type()) {
            return Err("編集不可のタグは削除できません".into());
        }
        self.edit_tags(&self.targets(), &[], &[tag])
    }

    pub(crate) fn delete(&mut self, targets: &[ItemId]) -> Outcome {
        self.run_edit(targets, &[(QueryType::Untag, "item_id:".into())])
    }

    fn click_item(&mut self, id: ItemId) {
        let selecting = self.trash_mode || !self.list.selected().is_empty();
        let position = self.items.iter().position(|item| item.id == id);
        match position {
            Some(position) if selecting && self.focus.is_empty() => {
                self.list.toggle_selected(position as u32);
            }
            _ => self.focus_on(vec![id]),
        }
    }

    fn focus_on(&mut self, ids: Vec<ItemId>) {
        if !ids.is_empty() {
            self.focus = ids;
            self.side.show_selected_tab();
        }
    }

    fn leave(&mut self) {
        if self.focus.is_empty() {
            self.list.clear_selection();
            self.trash_mode = false;
        }
        self.focus.clear();
    }

    fn open_focused(&mut self) -> Outcome {
        let items = self.found(&self.focus);
        self.focus.clear();
        if let [item] = items.as_slice() {
            if let Some(query) = open_query(item) {
                return self.set_query(&query);
            }
        }
        let paths: Vec<String> = items
            .iter()
            .filter_map(item_path)
            .map(|path| path.display().to_string())
            .collect();
        self.note(format!("外部アプリで開く: {}", paths.join(", ")));
        Ok(())
    }

    fn registered(&self, index: usize) {
        let query = &self.favorites.entries[index].query;
        self.note(format!("お気に入りに登録: {query}"));
        self.left_pane.reveal_favorite(index);
        self.left_pane.flash_favorite(index);
    }

    fn add_favorite(&mut self, query: &str, slot: Option<usize>) -> Outcome {
        let index = self.favorites.add(query, slot)?;
        self.registered(index);
        Ok(())
    }

    pub(crate) fn register_favorite(
        &mut self,
        query: &str,
        slot: Option<usize>,
    ) -> Outcome {
        let existing = self.favorites.registration_index(query);
        match existing.zip(slot) {
            Some((index, _)) => self.favorites.pin_at(index, slot),
            None => self.add_favorite(query, slot),
        }
    }

    fn toggle_favorite(&mut self, query: &str) -> Outcome {
        let query = normalized(query);
        let removed = format!("お気に入りから削除: {query}");
        match self.favorites.toggle_current(query)? {
            Some(index) => self.registered(index),
            None => self.note(removed),
        }
        Ok(())
    }

    pub(crate) fn set_home(&mut self, query: &str) -> Outcome {
        self.favorites.set_home(query)?;
        let home = self.favorites.home_query();
        self.note(format!("ホームを設定: {home}"));
        Ok(())
    }

    fn select_history(&mut self, age: usize) -> Outcome {
        if !self.query.select_history(age)? {
            return Ok(());
        }
        self.leave();
        self.note(format!("クエリ実行: {}", self.query.committed));
        self.search(PAGE_SIZE)
    }

    fn scroll_history(&mut self, delta: isize, visible_rows: usize) -> Outcome {
        self.query.scroll_history(delta, visible_rows)
    }

    fn start_rename(&self, index: usize) -> Outcome {
        self.left_pane.begin_rename(index);
        Ok(())
    }

    fn open_icon_picker(&self, index: usize) -> Outcome {
        self.left_pane.open_icon_picker(index);
        Ok(())
    }

    fn open_history_icon_picker(&self, query: &str) -> Outcome {
        self.left_pane.open_history_icon_picker(query);
        Ok(())
    }

    fn set_icon(&mut self, query: &str, icon: Option<String>) -> Outcome {
        match icon {
            Some(icon) => self.favorites.set_query_theme_icon(query, &icon),
            None => self.favorites.clear_query_icon(query),
        }
    }

    fn select_pin_set(&mut self, index: usize) -> Outcome {
        let prev = self.favorites.active_pin_set();
        let next = self.favorites.select_pin_set(index)?;
        if let Err(error) = self.ui_prefs.set_active_pin_set(next) {
            self.favorites.clamp_active_pin_set(prev);
            return Err(error);
        }
        self.left_pane.reset_pinned_scroll();
        Ok(())
    }

    fn step_pin_set(&mut self, delta: isize) -> Outcome {
        let prev = self.favorites.active_pin_set();
        let Some(next) = self.favorites.step_pin_set(delta) else {
            return Ok(());
        };
        if let Err(error) = self.ui_prefs.set_active_pin_set(next) {
            self.favorites.clamp_active_pin_set(prev);
            return Err(error);
        }
        self.left_pane.reset_pinned_scroll();
        Ok(())
    }

    fn create_pin_set(&mut self) -> Outcome {
        let next = self.favorites.create_pin_set()?;
        self.left_pane.reset_pinned_scroll();
        self.ui_prefs.set_active_pin_set(next)
    }

    fn start_rename_pin_set(&self) -> Outcome {
        self.left_pane.begin_rename_pin_set();
        Ok(())
    }

    fn open_pin_set_icon_picker(&self) -> Outcome {
        self.left_pane.open_pin_set_icon_picker();
        Ok(())
    }

    fn set_pin_set_icon(
        &mut self,
        index: usize,
        icon: Option<String>,
    ) -> Outcome {
        match icon {
            Some(icon) => self.favorites.set_pin_set_theme_icon(index, &icon),
            None => self.favorites.clear_pin_set_icon(index),
        }
    }

    fn delete_pin_set(&mut self, index: usize) -> Outcome {
        let next = self.favorites.delete_pin_set(index)?;
        self.left_pane.reset_pinned_scroll();
        self.ui_prefs.set_active_pin_set(next)
    }

    fn set_left_pane_split(&mut self, split: PaneSplit) -> Outcome {
        match split.is_custom() {
            true => self.ui_prefs.set_split(split)?,
            false => self.ui_prefs.reset_split()?,
        }
        self.left_pane.set_split(split);
        Ok(())
    }

    fn handle_left_pane(&mut self, msg: Msg) -> Outcome {
        match msg {
            Msg::SelectHistory(age) => self.select_history(age),
            Msg::ScrollHistory(d, n) => self.scroll_history(d, n),
            Msg::ToggleFavorite(query) => self.toggle_favorite(&query),
            Msg::RegisterFavorite(q, slot) => self.register_favorite(&q, slot),
            Msg::RemoveFavorite(i) => self.favorites.remove(i),
            Msg::PinFavorite(i, slot) => self.favorites.pin_at(i, slot),
            Msg::UnpinFavorite(i) => self.favorites.unpin(i),
            Msg::RenameFavorite(i, name) => self.favorites.set_name(i, &name),
            Msg::StartRenameFavorite(i) => self.start_rename(i),
            Msg::SetQueryIcon(q, icon) => self.set_icon(&q, icon),
            Msg::SetQuerySymbol(q, raw) => {
                self.favorites.set_query_symbol(&q, &raw)
            }
            Msg::OpenIconPicker(i) => self.open_icon_picker(i),
            Msg::OpenHistoryIconPicker(q) => self.open_history_icon_picker(&q),
            Msg::SelectPinSet(i) => self.select_pin_set(i),
            Msg::StepPinSet(d) => self.step_pin_set(d),
            Msg::CreatePinSet => self.create_pin_set(),
            Msg::StartRenamePinSet => self.start_rename_pin_set(),
            Msg::RenamePinSet(i, name) => {
                self.favorites.rename_pin_set(i, &name)
            }
            Msg::OpenPinSetIconPicker => self.open_pin_set_icon_picker(),
            Msg::SetPinSetIcon(i, icon) => self.set_pin_set_icon(i, icon),
            Msg::SetPinSetSymbol(i, raw) => {
                self.favorites.set_pin_set_symbol(i, &raw)
            }
            Msg::DeletePinSet(i) => self.delete_pin_set(i),
            Msg::SetHome(query) => self.set_home(&query),
            Msg::TogglePaneFocus(area) => {
                self.left_pane.toggle_focus(area);
                Ok(())
            }
            Msg::SetLeftPaneSplit(split) => self.set_left_pane_split(split),
            _ => Ok(()),
        }
    }

    fn open_settings(&mut self) -> Outcome {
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
            self.left_pane.set_show_headers(show);
            self.note("設定を保存しました");
        }
        Ok(())
    }

    fn open_first_run(&mut self) -> Outcome {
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

    fn handle(&mut self, msg: Msg) -> Outcome {
        match msg {
            Msg::SetQuery(text) => self.set_query(&text),
            Msg::AppendQuery(operator, operand) => {
                let next = self.query.joined(&operator, &operand);
                self.set_query(&next)
            }
            Msg::ReplaceBlock(index, value) => {
                let next = self.query.edited(|tokens| {
                    if let Some(token) = tokens.get_mut(index) {
                        *token = value;
                    }
                });
                self.set_query(&next)
            }
            Msg::DeleteBlock(index) => self.delete_block(index),
            Msg::SelectBlock(index, extend) => {
                self.query.select_block(index, extend);
                Ok(())
            }
            Msg::WrapBlocks => match self.query.wrapped() {
                Some(next) => self.set_query(&next),
                None => Err("連続する複数のブロックを選択してください".into()),
            },
            Msg::ToggleRawMode => {
                self.query.raw_mode = !self.query.raw_mode;
                Ok(())
            }
            Msg::UpdateDraft(text) => {
                self.query.set_draft(&text);
                Ok(())
            }
            Msg::CommitDraft => self.commit_draft(),
            Msg::ToggleView => {
                self.list_view = !self.list_view;
                Ok(())
            }
            Msg::Reload => self.search(PAGE_SIZE),
            Msg::NextPage => self.next_page(),
            Msg::ClickItem(id) => {
                self.click_item(id);
                Ok(())
            }
            Msg::ClickBackground | Msg::Escape => {
                self.leave();
                Ok(())
            }
            Msg::SelectionChanged if !self.list.selected().is_empty() => {
                self.side.show_selected_tab();
                Ok(())
            }
            Msg::FocusSelection => {
                self.focus_on(self.list.selected());
                Ok(())
            }
            Msg::Enter if self.focus.is_empty() => {
                self.focus_on(self.list.selected());
                Ok(())
            }
            Msg::Enter | Msg::OpenFocused => self.open_focused(),
            Msg::DeleteFocused => self.delete(&self.focus.clone()),
            Msg::DeleteSelected => self.delete(&self.list.selected()),
            Msg::ToggleTrash => {
                self.trash_mode = !self.trash_mode;
                Ok(())
            }
            Msg::CreateTag(tag) => self.create_tag(tag),
            Msg::MoreTags(list) => {
                self.side.load_more(list);
                Ok(())
            }
            Msg::SideAdd(text) => {
                match self.side.tab() {
                    SideTab::Selected => {
                        let tag = definable_tag(&text)?;
                        self.attach(&self.targets(), tag)?;
                    }
                    SideTab::Tags => self.create_tag(definable_tag(&text)?)?,
                    SideTab::Types => {
                        self.create_type(definable_type(&text)?)?;
                    }
                }
                self.side.clear_finder();
                Ok(())
            }
            Msg::RemoveTag(tag) => self.remove_tag(tag),
            Msg::StagedClicked(index) => self.staged_clicked(index),
            Msg::Dropped(payload, zone) => self.dropped(payload, zone),
            Msg::FilesDropped(paths) => self.files_dropped(paths),
            Msg::OpenSettings => self.open_settings(),
            Msg::OpenFirstRun => self.open_first_run(),
            other => self.handle_left_pane(other),
        }
    }

    fn create_type(&mut self, tag_type: TagType) -> Outcome {
        let created = self.db.create_type(&tag_type);
        let created = created
            .map_err(|error| format!("Type を登録できません: {error}"))?;
        if !created {
            self.note(format!("Type は既に存在します: {tag_type}"));
            return Ok(());
        }
        self.note(format!("Type を登録しました: {tag_type}"));
        self.reload()
    }

    fn create_tag(&mut self, tag: TypedTag) -> Outcome {
        let created = self.db.create_tag(&tag);
        let created = created
            .map_err(|error| format!("タグ定義を登録できません: {error}"))?;
        if !created {
            self.note(format!("タグ定義は既に存在します: {tag}"));
            return Ok(());
        }
        self.note(format!("タグ定義を登録しました: {tag}"));
        self.reload()
    }

    fn refresh(&self) {
        self.bar.show(&self.query, self.list_view);
        self.list.show(
            self.list_view,
            self.trash_mode,
            &self.found(&self.focus),
            self.missing.clone(),
        );
        let targets = self.targets();
        let tags = self.target_tags(&targets);
        self.side
            .show_inspector(targets.len(), tags, self.tags_epoch);
        self.side.show_stage(&self.staged, self.trash_mode);
        self.left_pane.show(&self.favorites, &self.query);
    }
}

fn layout(
    list: &Items,
    side: &Side,
    left_pane: &LeftPane,
    status: &gtk::Label,
) -> gtk::Box {
    let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
    center.append(&list.root);
    center.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    center.append(&side.stage);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_position(860);
    paned.set_resize_end_child(false);
    paned.set_shrink_end_child(false);
    paned.set_start_child(Some(&center));
    paned.set_end_child(Some(&side.inspector));
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    body.append(&left_pane.root);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    body.append(&paned);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&body);
    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    status.set_halign(gtk::Align::Start);
    status.set_margin_start(6);
    content.append(status);
    content
}

fn route_keys(window: &gtk::ApplicationWindow, ctx: &Ctx, modal: &Modal) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (ctx, modal, focus) = (ctx.clone(), modal.clone(), window.clone());
    keys.connect_key_pressed(move |_, key, _, _| {
        let typing = gtk::prelude::GtkWindowExt::focus(&focus)
            .is_some_and(|widget| widget.is::<gtk::Text>());
        let overlaid = modal.is_open() || ctx.panel.is_open();
        match key {
            gdk::Key::Escape if modal.is_open() => modal.cancel(),
            gdk::Key::Escape if ctx.panel.is_open() => ctx.panel.close(),
            gdk::Key::Escape if !typing => ctx.tx.emit(Msg::Escape),
            gdk::Key::Return | gdk::Key::KP_Enter if !typing && !overlaid => {
                ctx.tx.emit(Msg::Enter);
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

impl SimpleComponent for App {
    type Input = Msg;
    type Output = ();
    type Init = ();
    type Root = gtk::ApplicationWindow;
    type Widgets = ();

    fn init_root() -> Self::Root {
        let window = gtk::ApplicationWindow::new(&relm4::main_application());
        window.set_title(Some("TTFM Selector (Mock)"));
        window.set_default_size(1200, 780);
        window
    }

    fn init(
        _init: Self::Init,
        window: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        style::load_css();
        let db = Db::with_samples().expect("the sample data must be creatable");
        let tx = sender.input_sender().clone();
        let status = gtk::Label::new(Some("準備完了"));
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db: Rc::new(db),
            panel: Panel::new(&overlay),
        };
        let (list, side, bar) =
            (Items::new(&ctx), Side::new(&ctx), Bar::new(&ctx));
        let left_pane = LeftPane::new(&ctx);
        window.set_titlebar(Some(&bar.header));
        let content = layout(&list, &side, &left_pane, &status);
        overlay.set_child(Some(&content));
        window.set_child(Some(&overlay));
        let modal = Modal::new(&overlay, &bar.header);
        route_keys(&window, &ctx, &modal);
        let Startup {
            favorites,
            query,
            ui_prefs,
            problems,
        } = startup();
        let mut settings = Settings::default();
        settings.show_left_pane_headers = ui_prefs.data.show_headers;
        left_pane.set_show_headers(ui_prefs.data.show_headers);
        left_pane.set_split(ui_prefs.data.split);
        let mut model = App {
            db: ctx.db,
            window,
            bar,
            list,
            side,
            left_pane,
            modal,
            status,
            query,
            items: Vec::new(),
            has_more: false,
            focus: Vec::new(),
            trash_mode: false,
            list_view: false,
            staged: Vec::new(),
            favorites,
            ui_prefs,
            missing: None,
            tags_epoch: 0,
            settings,
        };
        if let Err(message) = model.reload() {
            model.note(message);
        }
        if !problems.is_empty() {
            model.note(problems.join(" / "));
        }
        model.refresh();
        ComponentParts { model, widgets: () }
    }

    fn update(&mut self, msg: Self::Input, _sender: ComponentSender<Self>) {
        if matches!(msg, Msg::NextPage) && !self.has_more {
            return;
        }
        if let Err(message) = self.handle(msg) {
            self.note(message);
            self.window.error_bell();
        }
        self.refresh();
    }
}

pub fn run() {
    let app = RelmApp::new("io.github.coponhub.selector.mock")
        .with_args(vec!["mock".to_string()]);
    app.run::<App>(());
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::{commit_draft_into, startup_in};
    use crate::model::favorites::{FavoritesStore, FAVORITES_FILE};
    use crate::model::history::HISTORY_FILE;
    use crate::model::pane_layout::PaneSplit;
    use crate::model::query::{QueryBar, STAR_QUERY};
    use crate::model::ui_prefs::{UiPrefsStore, UI_PREFS_FILE};
    use crate::test_support::TempHome;

    #[test]
    fn invalid_home_keeps_history_persistence() {
        let dir = TempHome::new("startup-invalid-home");
        fs::write(dir.join(FAVORITES_FILE), "home = \"a:1 |\"\n").unwrap();
        fs::write(dir.join(HISTORY_FILE), "status:todo\n").unwrap();

        let mut started = startup_in(Ok(dir.to_path_buf()));
        assert!(!started.problems.is_empty());
        assert_eq!(started.query.committed, STAR_QUERY);
        assert!(started.query.submit("project:selector").unwrap());

        let saved = fs::read_to_string(dir.join(HISTORY_FILE)).unwrap();
        assert!(saved.ends_with("project:selector\n"), "{saved}");
    }

    #[test]
    fn commit_draft_resets_whitespace_only_draft_and_startup_keeps_home() {
        let mut bar = QueryBar::new(STAR_QUERY);
        bar.set_draft("   ");
        assert!(commit_draft_into(&mut bar).is_none());
        assert_eq!(bar.history_slice().entries[0].text, STAR_QUERY);

        bar.set_draft("  status:todo  ");
        assert_eq!(
            commit_draft_into(&mut bar).as_deref(),
            Some("  status:todo  ")
        );

        let dir = TempHome::new("startup-ro-history");
        fs::write(dir.join(FAVORITES_FILE), "home = \"status:todo\"\n")
            .unwrap();
        fs::set_permissions(&*dir, fs::Permissions::from_mode(0o555)).unwrap();
        let started = startup_in(Ok(dir.to_path_buf()));
        fs::set_permissions(&*dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!started.problems.is_empty());
        assert_eq!(started.query.committed, "status:todo");
    }

    #[test]
    fn startup_loads_ui_prefs_and_falls_back_on_corrupt_file() {
        let dir = TempHome::new("startup-ui-prefs");
        let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        let split = PaneSplit {
            pinned_rows: Some(4),
            fav_rows: Some(6),
        };
        prefs.set_split(split).unwrap();
        prefs.set_show_headers(false).unwrap();

        let started = startup_in(Ok(dir.to_path_buf()));
        assert!(started.problems.is_empty(), "{:?}", started.problems);
        assert!(!started.ui_prefs.data.show_headers);
        assert_eq!(started.ui_prefs.data.split, split);

        fs::write(dir.join(UI_PREFS_FILE), "show_headers = [").unwrap();
        let broken = startup_in(Ok(dir.to_path_buf()));
        assert!(!broken.problems.is_empty());
        assert!(broken.ui_prefs.data.show_headers);
        assert!(!broken.ui_prefs.data.split.is_custom());
    }

    #[test]
    fn startup_syncs_and_clamps_active_pin_set_from_ui_prefs() {
        let dir = TempHome::new("startup-pin-set");
        let mut favs = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(favs.create_pin_set().unwrap(), 1);
        let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        prefs.set_active_pin_set(1).unwrap();

        let started = startup_in(Ok(dir.to_path_buf()));
        assert!(started.problems.is_empty(), "{:?}", started.problems);
        assert_eq!(started.favorites.active_pin_set(), 1);
        assert_eq!(started.ui_prefs.data.active_pin_set, 1);

        prefs.set_active_pin_set(9).unwrap();
        let clamped = startup_in(Ok(dir.to_path_buf()));
        assert!(clamped.problems.is_empty(), "{:?}", clamped.problems);
        assert_eq!(clamped.favorites.active_pin_set(), 1);
        assert_eq!(clamped.ui_prefs.data.active_pin_set, 1);
    }
}
