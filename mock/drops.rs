use std::path::PathBuf;

use ttfm::types::ItemId;
use ttfm::TypedTag;

use crate::app::{App, Outcome, Staged};
use crate::model::drop_plan::{drop_branches, merged};
use crate::model::tags::{id_query, item_title, tag_text};
use crate::ui::dnd::{Origin, Payload, Zone};

const UNKNOWN_FAVORITE: &str = "ドロップされたお気に入りが見つかりません";

impl App {
    fn stage(&mut self, entry: Staged) {
        if !self.staged.contains(&entry) {
            self.staged.push(entry);
        }
    }

    fn unstage(&mut self, index: usize) {
        if index < self.staged.len() {
            let entry = self.staged.remove(index);
            self.note(format!("仮置きから除去しました: {}", entry.text()));
        }
    }

    fn apply_query_to(&mut self, ids: &[ItemId]) -> Outcome {
        if self.query.error.is_some() {
            return Err("構文エラー中はドロップ操作を実行できません".into());
        }
        let branches = drop_branches(&self.query.committed)
            .map_err(|error| format!("クエリを解釈できません: {error}"))?;
        let branch = match branches.as_slice() {
            [] => {
                self.note("付与・削除可能なタグ条件がありません");
                return Ok(());
            }
            [only] => only.clone(),
            many => {
                let mut labels: Vec<String> =
                    many.iter().map(|branch| branch.label()).collect();
                labels.push("すべての分岐を適用する".to_string());
                let hint = gtk_label("反映する OR 分岐を選択してください");
                let title = "OR 条件タグ付与の選択";
                match self.modal.ask(title, &hint, &labels) {
                    None => return Ok(()),
                    Some(index) if index == many.len() => merged(many),
                    Some(index) => many[index].clone(),
                }
            }
        };
        self.edit_tags(ids, &branch.add, &branch.remove)
    }

    pub(crate) fn files_dropped(&mut self, paths: Vec<PathBuf>) -> Outcome {
        let lookup =
            |error: anyhow::Error| format!("登録状況を確認できません: {error}");
        let mut ids = self.db.ids_of(&paths).map_err(lookup)?;
        if ids.len() < paths.len() {
            let names: Vec<String> =
                paths.iter().map(|p| p.display().to_string()).collect();
            let text =
                format!("{}\nを indexing して登録しますか？", names.join("\n"));
            let title = "未登録ファイルの追加";
            if self.modal.ask_text(title, &text, &["登録"]).is_none() {
                return Ok(());
            }
            let registered = self.db.register(&paths);
            ids = registered
                .map_err(|error| format!("登録に失敗しました: {error}"))?;
            self.reload()?;
        }
        self.apply_query_to(&ids)
    }

    pub(crate) fn staged_clicked(&mut self, index: usize) -> Outcome {
        let Some(entry) = self.staged.get(index).cloned() else {
            return Ok(());
        };
        let targets = self.targets();
        match entry {
            Staged::Item(id, _) => self.apply_query_to(&[id]),
            Staged::Tag(tag) if targets.is_empty() => {
                self.append_query(tag_text(&tag))
            }
            Staged::Tag(tag) => self.attach(&targets, tag),
            Staged::Type(tag_type) => self.append_query(format!("{tag_type}:")),
        }
    }

    fn drop_on_trash(&mut self, payload: Payload) -> Outcome {
        match payload {
            Payload::Items(ids) => self.delete(&ids),
            Payload::StagedItem(index, _)
            | Payload::Tag(_, Origin::Staged(index))
            | Payload::Type(_, Origin::Staged(index)) => {
                self.unstage(index);
                Ok(())
            }
            Payload::Tag(_, Origin::Block(index))
            | Payload::Type(_, Origin::Block(index)) => {
                self.delete_block(index)
            }
            Payload::Tag(tag, Origin::Inspector) => self.remove_tag(tag),
            Payload::Tag(..)
            | Payload::Type(..)
            | Payload::Query(_)
            | Payload::Favorite(_) => {
                Err("一覧やクエリは直接削除できません".into())
            }
        }
    }

    fn drop_on_stage(&mut self, payload: Payload) {
        match payload {
            Payload::Items(ids) => {
                for id in &ids {
                    let item = self.items.iter().find(|item| item.id == *id);
                    let title = item.map(item_title);
                    let title = title.unwrap_or_else(|| id.to_string());
                    self.stage(Staged::Item(*id, title));
                }
                self.list.clear_selection();
                self.focus.clear();
                self.note(format!(
                    "下ペインへ仮置きしました ({} 件)",
                    ids.len()
                ));
            }
            Payload::Tag(tag, _) => self.stage(Staged::Tag(tag)),
            Payload::Type(tag_type, _) => self.stage(Staged::Type(tag_type)),
            Payload::StagedItem(..)
            | Payload::Query(_)
            | Payload::Favorite(_) => {}
        }
    }

    fn favorite_query(&self, index: usize) -> Option<String> {
        let entry = self.favorites.entries.get(index);
        entry.map(|entry| entry.query.clone())
    }

    fn payload_query(&self, payload: &Payload) -> Option<String> {
        let query = match payload {
            Payload::Query(query) => query.clone(),
            Payload::Favorite(index) => self.favorite_query(*index)?,
            Payload::Tag(tag, _) => tag_text(tag),
            Payload::Type(tag_type, _) => format!("{tag_type}:*"),
            Payload::Items(ids) => id_query(ids),
            Payload::StagedItem(_, id) => staged_query(*id),
        };
        Some(query)
    }

    fn recalled(&self, payload: Payload, zone: &Zone) -> Payload {
        let keeps = matches!(zone, Zone::Pinned(_) | Zone::Favorites);
        let Payload::Favorite(index) = payload else {
            return payload;
        };
        match self.favorite_query(index) {
            Some(query) if !keeps => Payload::Query(query),
            _ => payload,
        }
    }

    fn drop_on_home(&mut self, payload: Payload) -> Outcome {
        let query = self.payload_query(&payload).ok_or(UNKNOWN_FAVORITE)?;
        self.set_home(&query)
    }

    fn drop_on_pinned(
        &mut self,
        payload: Payload,
        slot: Option<usize>,
    ) -> Outcome {
        let slot = Some(slot.unwrap_or(usize::MAX));
        if let Payload::Favorite(index) = payload {
            return self.favorites.pin_at(index, slot);
        }
        let query = self.payload_query(&payload).ok_or(UNKNOWN_FAVORITE)?;
        self.register_favorite(&query, slot)
    }

    fn drop_on_favorites(&mut self, payload: Payload) -> Outcome {
        if let Payload::Favorite(index) = payload {
            return self.favorites.unpin(index);
        }
        let query = self.payload_query(&payload).ok_or(UNKNOWN_FAVORITE)?;
        self.register_favorite(&query, None)
    }

    fn drop_on_query(&mut self, payload: Payload) -> Outcome {
        let ids = match payload {
            Payload::Tag(tag, _) => return self.append_query(tag_text(&tag)),
            Payload::Type(tag_type, _) => {
                return self.append_query(format!("{tag_type}:"));
            }
            Payload::Query(query) => return self.set_query(&query),
            Payload::Favorite(_) => return Err(UNKNOWN_FAVORITE.into()),
            Payload::Items(ids) => ids,
            Payload::StagedItem(_, id) => vec![id],
        };
        let operands: Vec<String> =
            ids.iter().map(|id| id_query(&[*id])).collect();
        let next = self.query.appended(&operands);
        self.set_query(&next)
    }

    fn drop_on_items(
        &mut self,
        payload: Payload,
        onto: Vec<ItemId>,
    ) -> Outcome {
        match payload {
            Payload::Items(ids) => self.apply_query_to(&ids),
            Payload::StagedItem(_, id) => self.apply_query_to(&[id]),
            Payload::Tag(tag, _) => self.attach(&onto, tag),
            Payload::Type(..) => Err("Type はアイテムに付与できません".into()),
            Payload::Query(query) => self.set_query(&query),
            Payload::Favorite(_) => Err(UNKNOWN_FAVORITE.into()),
        }
    }

    fn drop_on_chip(&mut self, payload: Payload, tag: TypedTag) -> Outcome {
        match payload {
            Payload::Items(ids) => self.attach(&ids, tag),
            Payload::StagedItem(_, id) => self.attach(&[id], tag),
            other => self.drop_on_side(other),
        }
    }

    fn drop_on_side(&mut self, payload: Payload) -> Outcome {
        match payload {
            Payload::Type(..) | Payload::Query(_) => Ok(()),
            Payload::Favorite(_) => Ok(()),
            other => self.drop_on_items(other, self.targets()),
        }
    }

    pub(crate) fn dropped(&mut self, payload: Payload, zone: Zone) -> Outcome {
        let payload = self.recalled(payload, &zone);
        match zone {
            Zone::Trash => self.drop_on_trash(payload),
            Zone::Stage => {
                self.drop_on_stage(payload);
                Ok(())
            }
            Zone::Home => self.drop_on_home(payload),
            Zone::Pinned(slot) => self.drop_on_pinned(payload, slot),
            Zone::Favorites => self.drop_on_favorites(payload),
            Zone::Query => self.drop_on_query(payload),
            Zone::Center => self.drop_on_items(payload, self.targets()),
            Zone::Item(id) => {
                self.drop_on_items(payload, self.drag_targets(id))
            }
            Zone::Side => self.drop_on_side(payload),
            Zone::Chip(tag) => self.drop_on_chip(payload, tag),
        }
    }
}

fn gtk_label(text: &str) -> relm4::gtk::Label {
    relm4::gtk::Label::new(Some(text))
}

fn staged_query(id: ItemId) -> String {
    id_query(&[id])
}
