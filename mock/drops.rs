use std::path::PathBuf;

use ttfm::types::ItemId;
use ttfm::TypedTag;

use crate::app::{App, Outcome, StageClickOutcome, StageId, Staged};
use crate::model::drop_plan::{drop_branches, merged};
use crate::model::query::{apply_func_to_block, QueryFunc};
use crate::model::stage::tags_query;
use crate::model::tags::{id_query, item_title, tag_text};
use crate::ui::dnd::{extract_cut_types, Origin, Payload, Zone};

const UNKNOWN_FAVORITE: &str = "ドロップされたお気に入りが見つかりません";

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SideTagAction {
    Attach(Vec<TypedTag>),
    Untag(Vec<TypedTag>),
    Ignore,
}

pub(crate) fn staged_payload_id(payload: &Payload) -> Option<StageId> {
    match payload {
        Payload::StagedItems(id, _) => Some(*id),
        Payload::Tag(_, Origin::Staged(id))
        | Payload::Tags(_, Origin::Staged(id))
        | Payload::Type(_, Origin::Staged(id))
        | Payload::Types(_, Origin::Staged(id)) => Some(*id),
        _ => None,
    }
}

pub(crate) fn cut_type_payload_id(payload: &Payload) -> Option<u64> {
    match payload {
        Payload::Type(_, Origin::CutType(id))
        | Payload::Types(_, Origin::CutType(id))
        | Payload::CutOperand(_, id) => Some(*id),
        _ => None,
    }
}

pub(crate) fn should_auto_demote_stage_drop(zone: &Zone) -> bool {
    !matches!(zone, Zone::Stage | Zone::Trash)
}

pub(crate) fn should_auto_clear_finder_drop(zone: &Zone) -> bool {
    !matches!(
        zone,
        Zone::Side
            | Zone::SideSelected
            | Zone::SideTypeTab
            | Zone::SideFuncButton(_)
            | Zone::SideFinder
            | Zone::Chip(..)
    )
}

/// Resolve right-pane finder drops to a single filter query string.
pub(crate) fn side_filter_drop_target(
    payload: &Payload,
    zone: &Zone,
) -> Option<String> {
    match (zone, payload) {
        (Zone::SideFinder, Payload::Type(tag_type, _)) => {
            Some(format!("{tag_type}:"))
        }
        (Zone::SideFinder, Payload::Tag(tag, _)) => {
            Some(format!("{}:{}", tag.tag_type(), tag.label.as_str()))
        }
        _ => None,
    }
}

/// Resolve right-pane tag drops between the selected frame and tag library.
pub(crate) fn side_tag_drop_action(
    payload: &Payload,
    in_selected: bool,
) -> Option<SideTagAction> {
    let (tags, origin) = match payload {
        Payload::Tag(tag, origin) => (vec![tag.clone()], *origin),
        Payload::Tags(tags, origin) => (tags.clone(), *origin),
        _ => return None,
    };
    let action = match (in_selected, origin) {
        (true, Origin::Inspector) => SideTagAction::Ignore,
        (true, _) => SideTagAction::Attach(tags),
        (false, Origin::Inspector) => SideTagAction::Untag(tags),
        (false, _) => SideTagAction::Ignore,
    };
    Some(action)
}

impl App {
    pub(crate) fn stage(&mut self, entry: Staged) {
        self.staged.push_explicit(entry);
    }

    fn unstage(&mut self, id: StageId) {
        if let Some(text) = self.staged.remove_by_id(id) {
            self.note(format!("仮置きから除去しました: {text}"));
        }
    }

    pub(crate) fn item_title_by_id(&self, id: ItemId) -> String {
        if let Some(item) = self.items.iter().find(|item| item.id == id) {
            return item_title(item);
        }
        // DB 補完取得に失敗した場合は識別子文字列へフォールバックする。
        let fetched = self.db.items(&id_query(&[id])).ok();
        fetched
            .and_then(|list| list.first().map(item_title))
            .unwrap_or_else(|| id.to_string())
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

    pub(crate) fn staged_clicked(&mut self, id: StageId) -> Outcome {
        match self.staged.click_stage(id) {
            StageClickOutcome::Missing
            | StageClickOutcome::BoostedOnly { .. } => return Ok(()),
            StageClickOutcome::OpenPinned
            | StageClickOutcome::BoostedAndOpen { .. } => {}
        }
        let Some(entry) = self.staged.get(id).cloned() else {
            return Ok(());
        };
        match entry {
            Staged::Items(items) => {
                let ids: Vec<ItemId> =
                    items.into_iter().map(|(id, _)| id).collect();
                self.focus_on(ids);
            }
            Staged::Tags(tags) => match tags.as_slice() {
                [tag] => self.focus_tag(tag),
                many if !many.is_empty() => self.focus_tags(many),
                _ => {}
            },
            Staged::Types(types) => match types.as_slice() {
                [tag_type] => self.focus_type(tag_type),
                many if !many.is_empty() => self.focus_types(many),
                _ => {}
            },
        }
        Ok(())
    }

    fn drop_on_trash(&mut self, payload: Payload) -> Outcome {
        match payload {
            Payload::Items(ids) => self.delete(&ids),
            Payload::StagedItems(id, _)
            | Payload::Tag(_, Origin::Staged(id))
            | Payload::Tags(_, Origin::Staged(id))
            | Payload::Type(_, Origin::Staged(id))
            | Payload::Types(_, Origin::Staged(id)) => {
                self.unstage(id);
                Ok(())
            }
            Payload::Tag(_, Origin::Block(index))
            | Payload::Type(_, Origin::Block(index)) => {
                self.delete_block(index)
            }
            Payload::Type(_, Origin::CutType(id))
            | Payload::Types(_, Origin::CutType(id))
            | Payload::CutOperand(_, id) => {
                self.side.remove_cut_type(id);
                Ok(())
            }
            Payload::Tag(tag, Origin::Inspector) => self.remove_tag(tag),
            Payload::Tags(tags, Origin::Inspector) => self.remove_tags(&tags),
            Payload::Tag(tag, Origin::Library) => {
                self.start_delete_library_tags(&[tag])
            }
            Payload::Tags(tags, Origin::Library) => {
                self.start_delete_library_tags(&tags)
            }
            Payload::Type(tag_type, Origin::Library) => {
                self.start_delete_library_types(&[tag_type])
            }
            Payload::Types(types, Origin::Library) => {
                self.start_delete_library_types(&types)
            }
            Payload::Tag(..)
            | Payload::Tags(..)
            | Payload::Type(..)
            | Payload::Types(..)
            | Payload::Query(_)
            | Payload::Operand(_)
            | Payload::Func(_)
            | Payload::Favorite(_) => {
                Err("選択された項目は削除できません".into())
            }
        }
    }

    fn drop_on_stage(&mut self, payload: Payload) {
        match payload {
            Payload::Items(ids) => {
                let count = ids.len();
                let entries: Vec<(ItemId, String)> = ids
                    .into_iter()
                    .map(|id| (id, self.item_title_by_id(id)))
                    .collect();
                self.stage(Staged::Items(entries));
                self.list.clear_selection();
                self.clear_focus();
                self.note(format!("下ペインへ仮置きしました ({count} 件)"));
            }
            Payload::StagedItems(id, _)
            | Payload::Tag(_, Origin::Staged(id))
            | Payload::Tags(_, Origin::Staged(id))
            | Payload::Type(_, Origin::Staged(id))
            | Payload::Types(_, Origin::Staged(id)) => {
                if self.staged.promote_by_id(id) {
                    self.note("仮置きへ昇格しました");
                }
            }
            Payload::Tag(tag, _) => {
                self.stage(Staged::single_tag(tag));
            }
            Payload::Tags(tags, _) => {
                let count = tags.len();
                self.stage(Staged::Tags(tags));
                self.side.clear_tag_selection();
                self.note(format!("下ペインへ仮置きしました ({count} 件)"));
            }
            Payload::Type(tag_type, _) => {
                self.stage(Staged::single_type(tag_type));
            }
            Payload::Types(types, _) => {
                let count = types.len();
                self.stage(Staged::Types(types));
                self.side.clear_type_selection();
                self.note(format!("下ペインへ仮置きしました ({count} 件)"));
            }
            Payload::Query(_)
            | Payload::Operand(_)
            | Payload::CutOperand(_, _)
            | Payload::Func(_)
            | Payload::Favorite(_) => {}
        }
    }

    fn favorite_query(&self, index: usize) -> Option<String> {
        let entry = self.favorites.entries.get(index);
        entry.map(|entry| entry.query.clone())
    }

    fn payload_query(&self, payload: &Payload) -> Option<String> {
        payload_query_with(payload, |i| self.favorite_query(i))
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
            Payload::Tags(tags, _) => {
                let operands: Vec<String> = tags.iter().map(tag_text).collect();
                let next = self.query.appended_all(&operands);
                return self.set_query(&next);
            }
            Payload::Type(tag_type, _) => {
                return self.append_query(format!("{tag_type}:"));
            }
            Payload::Types(types, _) => {
                let operands: Vec<String> =
                    types.iter().map(|t| format!("{t}:")).collect();
                let next = self.query.appended_all(&operands);
                return self.set_query(&next);
            }
            Payload::Query(query) => return self.set_query(&query),
            Payload::Operand(operand) | Payload::CutOperand(operand, _) => {
                self.append_query(operand)?;
                self.side.consume_func_oneshot();
                return Ok(());
            }
            Payload::Func(_) => return Ok(()),
            Payload::Favorite(_) => return Err(UNKNOWN_FAVORITE.into()),
            Payload::Items(ids) | Payload::StagedItems(_, ids) => ids,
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
            Payload::Items(ids) | Payload::StagedItems(_, ids) => {
                self.apply_query_to(&ids)
            }
            Payload::Tag(tag, _) => self.attach(&onto, tag),
            Payload::Tags(tags, _) => self.attach_many(&onto, &tags),
            Payload::Type(..) | Payload::Types(..) => {
                Err("Type はアイテムに付与できません".into())
            }
            Payload::Query(query) => self.set_query(&query),
            Payload::Operand(_)
            | Payload::CutOperand(_, _)
            | Payload::Func(_) => Ok(()),
            Payload::Favorite(_) => Err(UNKNOWN_FAVORITE.into()),
        }
    }

    fn drop_on_chip(
        &mut self,
        payload: Payload,
        tag: TypedTag,
        origin: Origin,
    ) -> Outcome {
        match payload {
            Payload::Items(ids) | Payload::StagedItems(_, ids) => {
                self.attach(&ids, tag)
            }
            other => self.drop_on_side(other, origin == Origin::Inspector),
        }
    }

    fn drop_on_side(&mut self, payload: Payload, in_selected: bool) -> Outcome {
        if let Some(action) = side_tag_drop_action(&payload, in_selected) {
            return match action {
                SideTagAction::Attach(tags) => {
                    self.attach_many(&self.inspector_targets(), &tags)
                }
                SideTagAction::Untag(tags) => self.remove_tags(&tags),
                SideTagAction::Ignore => Ok(()),
            };
        }
        match payload {
            Payload::Type(..)
            | Payload::Types(..)
            | Payload::Query(_)
            | Payload::Operand(_)
            | Payload::CutOperand(_, _)
            | Payload::Func(_)
            | Payload::Favorite(_) => Ok(()),
            other => self.drop_on_items(other, self.inspector_targets()),
        }
    }

    fn drop_on_query_block(
        &mut self,
        payload: Payload,
        index: usize,
    ) -> Outcome {
        let Payload::Func(func) = payload else {
            return Ok(());
        };
        let tokens = self.query.blocks();
        let Some(next) = apply_func_to_block(&tokens, index, func) else {
            return Ok(());
        };
        self.set_query(&next)?;
        self.side.consume_func_oneshot();
        Ok(())
    }

    fn drop_on_side_func_button(&mut self, payload: Payload) {
        let func = self.side.current_func();
        if func == QueryFunc::Id {
            return;
        }
        let expr = match &payload {
            Payload::Tag(tag, _) => Some(tag_text(tag)),
            Payload::Tags(tags, _) if !tags.is_empty() => {
                Some(tags_query(tags))
            }
            Payload::Type(ty, _) => Some(format!("{ty}:")),
            Payload::Types(tys, _) if !tys.is_empty() => Some(
                tys.iter()
                    .map(|t| format!("{t}:"))
                    .collect::<Vec<_>>()
                    .join(" | "),
            ),
            _ => None,
        };
        let Some(expr) = expr else {
            return;
        };
        self.side.add_cut_operand(func.apply(&expr));
        if func != QueryFunc::Id {
            self.side.consume_func_oneshot();
        }
    }

    pub(crate) fn dropped(&mut self, payload: Payload, zone: Zone) -> Outcome {
        let payload = self.recalled(payload, &zone);
        let staged_id = staged_payload_id(&payload);
        let cut_id = cut_type_payload_id(&payload);
        let outcome = match &zone {
            Zone::Trash => self.drop_on_trash(payload),
            Zone::Stage => {
                self.drop_on_stage(payload);
                Ok(())
            }
            Zone::Home => self.drop_on_home(payload),
            Zone::Pinned(slot) => self.drop_on_pinned(payload, *slot),
            Zone::Favorites => self.drop_on_favorites(payload),
            Zone::Query => self.drop_on_query(payload),
            Zone::QueryBlock(index) => {
                self.drop_on_query_block(payload, *index)
            }
            Zone::Center => self.drop_on_items(payload, self.targets()),
            Zone::Item(id) => {
                self.drop_on_items(payload, self.drag_targets(*id))
            }
            Zone::Side => self.drop_on_side(payload, false),
            Zone::SideSelected => self.drop_on_side(payload, true),
            Zone::SideTypeTab => {
                if let Some(types) = extract_cut_types(&payload) {
                    self.side.add_cut_types(types);
                }
                Ok(())
            }
            Zone::SideFuncButton(_) => {
                self.drop_on_side_func_button(payload);
                Ok(())
            }
            Zone::SideFinder => {
                if let Some(query) = side_filter_drop_target(&payload, &zone) {
                    self.side.apply_finder_filter(&query);
                }
                Ok(())
            }
            Zone::Chip(tag, origin) => {
                let (tag, origin) = (tag.clone(), *origin);
                self.drop_on_chip(payload, tag, origin)
            }
        };
        if outcome.is_ok() {
            if let Some(id) = staged_id {
                if should_auto_demote_stage_drop(&zone) {
                    self.staged.demote_by_id(id);
                }
            }
            if let Some(id) = cut_id {
                self.side.remove_cut_type(id);
            }
            if should_auto_clear_finder_drop(&zone) {
                self.side.clear_finder_if_unpinned();
            }
        }
        outcome
    }
}

fn payload_query_with(
    payload: &Payload,
    favorite: impl FnOnce(usize) -> Option<String>,
) -> Option<String> {
    let query = match payload {
        Payload::Query(query)
        | Payload::Operand(query)
        | Payload::CutOperand(query, _) => query.clone(),
        Payload::Func(_) => return None,
        Payload::Favorite(index) => favorite(*index)?,
        Payload::Tag(tag, _) => tag_text(tag),
        Payload::Tags(tags, _) => tags_query(tags),
        Payload::Type(tag_type, _) => format!("{tag_type}:*"),
        Payload::Types(types, _) => types
            .iter()
            .map(|t| format!("{t}:*"))
            .collect::<Vec<_>>()
            .join(" & "),
        Payload::Items(ids) | Payload::StagedItems(_, ids) => id_query(ids),
    };
    Some(query)
}

fn gtk_label(text: &str) -> relm4::gtk::Label {
    relm4::gtk::Label::new(Some(text))
}

#[cfg(test)]
mod tests {
    use ttfm::types::ItemId;

    use super::{
        cut_type_payload_id, payload_query_with, should_auto_demote_stage_drop,
        side_filter_drop_target, side_tag_drop_action, staged_payload_id,
        SideTagAction,
    };
    use crate::model::query::QueryFunc;
    use crate::model::tags::parse_tag;
    use crate::ui::dnd::{Origin, Payload, Zone};

    #[test]
    fn side_tag_drop_action_distinguishes_attach_untag_and_same_area() {
        let proj = parse_tag("project:selector").unwrap();
        let todo = parse_tag("status:todo").unwrap();
        let many = vec![proj.clone(), todo.clone()];

        let lib_single = Payload::Tag(proj.clone(), Origin::Library);
        let ins_single = Payload::Tag(todo.clone(), Origin::Inspector);
        let staged_single = Payload::Tag(proj.clone(), Origin::Staged(1));
        let block_single = Payload::Tag(proj.clone(), Origin::Block(0));
        assert_eq!(
            side_tag_drop_action(&lib_single, true),
            Some(SideTagAction::Attach(vec![proj.clone()]))
        );
        assert_eq!(
            side_tag_drop_action(&lib_single, false),
            Some(SideTagAction::Ignore)
        );
        assert_eq!(
            side_tag_drop_action(&ins_single, false),
            Some(SideTagAction::Untag(vec![todo.clone()]))
        );
        assert_eq!(
            side_tag_drop_action(&ins_single, true),
            Some(SideTagAction::Ignore)
        );
        assert_eq!(
            side_tag_drop_action(&staged_single, true),
            Some(SideTagAction::Attach(vec![proj.clone()]))
        );
        assert_eq!(
            side_tag_drop_action(&staged_single, false),
            Some(SideTagAction::Ignore)
        );
        assert_eq!(
            side_tag_drop_action(&block_single, true),
            Some(SideTagAction::Attach(vec![proj]))
        );
        assert_eq!(
            side_tag_drop_action(&block_single, false),
            Some(SideTagAction::Ignore)
        );

        let lib_many = Payload::Tags(many.clone(), Origin::Library);
        let ins_many = Payload::Tags(many.clone(), Origin::Inspector);
        assert_eq!(
            side_tag_drop_action(&lib_many, true),
            Some(SideTagAction::Attach(many.clone()))
        );
        assert_eq!(
            side_tag_drop_action(&lib_many, false),
            Some(SideTagAction::Ignore)
        );
        assert_eq!(
            side_tag_drop_action(&ins_many, false),
            Some(SideTagAction::Untag(many))
        );
        assert_eq!(
            side_tag_drop_action(&ins_many, true),
            Some(SideTagAction::Ignore)
        );

        assert_eq!(
            side_tag_drop_action(
                &Payload::Items(vec![ItemId::Stored(1)]),
                true
            ),
            None
        );
        assert_eq!(
            side_tag_drop_action(
                &Payload::Type(ttfm::TagType::from("status"), Origin::Library),
                true,
            ),
            None
        );
        assert_eq!(
            side_tag_drop_action(&Payload::Query("status:todo".into()), true),
            None
        );
    }

    #[test]
    fn payload_query_with_formats_staged_stacks_and_tags() {
        let items =
            Payload::StagedItems(0, vec![ItemId::Stored(3), ItemId::Stored(7)]);
        assert_eq!(
            payload_query_with(&items, |_| None).as_deref(),
            Some("item_id:3 | item_id:7")
        );

        let tags = Payload::Tags(
            vec![
                parse_tag("project:selector").unwrap(),
                parse_tag("status:todo").unwrap(),
            ],
            Origin::Library,
        );
        assert_eq!(
            payload_query_with(&tags, |_| None).as_deref(),
            Some("project:selector & status:todo")
        );

        let types = Payload::Types(
            vec![
                ttfm::TagType::from("project"),
                ttfm::TagType::from("status"),
            ],
            Origin::Library,
        );
        assert_eq!(
            payload_query_with(&types, |_| None).as_deref(),
            Some("project:* & status:*")
        );
        assert_eq!(
            payload_query_with(&Payload::Operand("tag:*".into()), |_| None)
                .as_deref(),
            Some("tag:*")
        );
    }

    #[test]
    fn side_filter_drop_target_maps_tab_and_finder_payloads() {
        let todo = parse_tag("status:todo").unwrap();
        let proj = parse_tag("project:selector").unwrap();
        let tag_lib = Payload::Tag(todo.clone(), Origin::Library);
        let tag_ins = Payload::Tag(todo.clone(), Origin::Inspector);
        let tags_many = Payload::Tags(vec![todo, proj], Origin::Library);
        let status_ty = ttfm::TagType::from("status");
        let proj_ty = ttfm::TagType::from("project");
        let type_lib = Payload::Type(status_ty.clone(), Origin::Library);
        let types_many =
            Payload::Types(vec![status_ty, proj_ty], Origin::Library);
        let items = Payload::Items(vec![ItemId::Stored(1)]);

        assert_eq!(side_filter_drop_target(&tag_lib, &Zone::SideTypeTab), None);
        assert_eq!(side_filter_drop_target(&tag_ins, &Zone::SideTypeTab), None);
        assert_eq!(
            side_filter_drop_target(&type_lib, &Zone::SideTypeTab),
            None
        );
        assert_eq!(
            side_filter_drop_target(&tags_many, &Zone::SideTypeTab),
            None
        );

        assert_eq!(
            side_filter_drop_target(&type_lib, &Zone::SideFinder),
            Some("status:".into())
        );
        assert_eq!(
            side_filter_drop_target(&tag_lib, &Zone::SideFinder),
            Some("status:todo".into())
        );
        assert_eq!(
            side_filter_drop_target(&tags_many, &Zone::SideFinder),
            None
        );
        assert_eq!(
            side_filter_drop_target(&types_many, &Zone::SideFinder),
            None
        );
        assert_eq!(side_filter_drop_target(&items, &Zone::SideFinder), None);
    }

    #[test]
    fn stage_and_cut_payload_helpers_resolve_ids_and_demote_rules() {
        let todo = parse_tag("status:todo").unwrap();
        let proj = parse_tag("project:selector").unwrap();
        let status_ty = ttfm::TagType::from("status");
        let proj_ty = ttfm::TagType::from("project");

        assert_eq!(
            staged_payload_id(&Payload::StagedItems(
                7,
                vec![ItemId::Stored(1)]
            )),
            Some(7)
        );
        assert_eq!(
            staged_payload_id(&Payload::Tag(todo.clone(), Origin::Staged(8))),
            Some(8)
        );
        assert_eq!(
            staged_payload_id(&Payload::Tags(
                vec![todo.clone(), proj.clone()],
                Origin::Staged(9),
            )),
            Some(9)
        );
        assert_eq!(
            staged_payload_id(&Payload::Type(
                status_ty.clone(),
                Origin::Staged(10),
            )),
            Some(10)
        );
        assert_eq!(
            staged_payload_id(&Payload::Types(
                vec![status_ty.clone(), proj_ty.clone()],
                Origin::Staged(11),
            )),
            Some(11)
        );
        assert_eq!(
            staged_payload_id(&Payload::Tag(todo.clone(), Origin::Library)),
            None
        );
        assert_eq!(
            staged_payload_id(&Payload::Type(
                status_ty.clone(),
                Origin::CutType(4),
            )),
            None
        );

        assert_eq!(
            cut_type_payload_id(&Payload::Type(
                status_ty.clone(),
                Origin::CutType(4),
            )),
            Some(4)
        );
        assert_eq!(
            cut_type_payload_id(&Payload::Types(
                vec![status_ty, proj_ty],
                Origin::CutType(5),
            )),
            Some(5)
        );
        assert_eq!(
            cut_type_payload_id(&Payload::Tag(todo, Origin::Staged(8))),
            None
        );

        assert!(!should_auto_demote_stage_drop(&Zone::Stage));
        assert!(!should_auto_demote_stage_drop(&Zone::Trash));
        assert!(should_auto_demote_stage_drop(&Zone::Query));
        assert!(should_auto_demote_stage_drop(&Zone::Center));
        assert!(should_auto_demote_stage_drop(&Zone::Item(ItemId::Stored(
            1
        ))));
        assert!(should_auto_demote_stage_drop(&Zone::SideTypeTab));
        assert!(should_auto_demote_stage_drop(&Zone::SideFinder));
        assert!(should_auto_demote_stage_drop(&Zone::SideSelected));
        assert!(should_auto_demote_stage_drop(&Zone::Side));
        assert!(should_auto_demote_stage_drop(&Zone::Chip(
            proj,
            Origin::Inspector,
        )));
        assert!(should_auto_demote_stage_drop(&Zone::Home));
        assert!(should_auto_demote_stage_drop(&Zone::Pinned(None)));
        assert!(should_auto_demote_stage_drop(&Zone::Favorites));
    }

    #[test]
    fn should_auto_clear_finder_drop_excludes_right_pane_zones() {
        use super::should_auto_clear_finder_drop;

        let tag = parse_tag("status:todo").unwrap();
        assert!(!should_auto_clear_finder_drop(&Zone::Side));
        assert!(!should_auto_clear_finder_drop(&Zone::SideSelected));
        assert!(!should_auto_clear_finder_drop(&Zone::SideTypeTab));
        assert!(!should_auto_clear_finder_drop(&Zone::SideFinder));
        assert!(!should_auto_clear_finder_drop(&Zone::Chip(
            tag,
            Origin::Library
        )));

        assert!(should_auto_clear_finder_drop(&Zone::Query));
        assert!(should_auto_clear_finder_drop(&Zone::Center));
        assert!(should_auto_clear_finder_drop(&Zone::Item(ItemId::Stored(
            1
        ))));
        assert!(should_auto_clear_finder_drop(&Zone::Stage));
        assert!(should_auto_clear_finder_drop(&Zone::Trash));
        assert!(should_auto_clear_finder_drop(&Zone::Favorites));
        assert!(should_auto_clear_finder_drop(&Zone::Home));
        assert!(!should_auto_clear_finder_drop(&Zone::SideFuncButton(
            QueryFunc::Id
        )));
        assert!(should_auto_clear_finder_drop(&Zone::QueryBlock(0)));
        assert_eq!(
            cut_type_payload_id(&Payload::CutOperand("sum(size:)".into(), 12)),
            Some(12)
        );
    }
}
