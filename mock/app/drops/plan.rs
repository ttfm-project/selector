use ttfm::types::{ItemId, SType};
use ttfm::{Item, TypedTag};

use crate::model::decal::{parse_type_query, DecalEntry, DecalEntryKind};
use crate::model::dnd::{AttachTarget, DefDragItem, DropItemTarget};
use crate::model::tags::item_title;
use crate::ui::decal_dialog::DecalSide;
use crate::ui::identicon::item_card_tab_content;
use relm4::gtk::prelude::Cast;

use super::App;

impl App {
    pub(super) fn favorite_query(&self, index: usize) -> Option<String> {
        self.favorites
            .entries
            .get(index)
            .map(|entry| entry.query.clone())
    }

    pub(super) fn resolve_attach_target(
        &self,
        target: AttachTarget,
    ) -> Vec<ItemId> {
        match target {
            AttachTarget::Explicit(ids) => ids,
            AttachTarget::Center => self.targets(),
            AttachTarget::Drag(id) => self.drag_targets(id),
            AttachTarget::Inspector => self.inspector_targets(),
        }
    }

    pub(super) fn resolve_def_item(&self, def: &DefDragItem) -> Option<Item> {
        match def {
            DefDragItem::Tag { tag, .. } => self.db.find_tag_item(tag),
            DefDragItem::Type { tag_type, .. } => {
                self.db.find_type_item(tag_type)
            }
        }
    }

    pub(super) fn resolve_target_def_item(
        &self,
        target: &DropItemTarget,
    ) -> Option<Item> {
        match target {
            DropItemTarget::TagDef { tag, .. } => self.db.find_tag_item(tag),
            DropItemTarget::TypeDef { tag_type, .. } => {
                self.db.find_type_item(tag_type)
            }
            DropItemTarget::Normal(_) => None,
        }
    }

    pub(super) fn build_decal_side(&self, items: &[Item]) -> DecalSide {
        match items {
            [only] => DecalSide::Single {
                title: item_title(only),
                icon: self.list.item_main_icon_widget(only, 32),
                kind_icon: Some(item_card_tab_content(only, 13).upcast()),
            },
            many => DecalSide::Stack {
                titles: many.iter().map(item_title).collect(),
            },
        }
    }

    pub(super) fn query_touches_rank(type_query: &str) -> bool {
        let Ok(parsed) = parse_type_query(type_query) else {
            return false;
        };
        let rank_entry = DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new(SType::Rank, 0_i64)),
            display: String::new(),
            explicit_only: false,
            is_special: false,
        };
        parsed.matches_entry(&rank_entry)
    }
}

pub(super) fn missing_item_ids(
    loaded: &[Item],
    wanted: &[ItemId],
) -> Vec<ItemId> {
    let mut missing = Vec::new();
    for id in wanted {
        if loaded.iter().any(|item| item.id == *id) || missing.contains(id) {
            continue;
        }
        missing.push(*id);
    }
    missing
}

pub(super) fn merge_selection_ids(
    prev: &[ItemId],
    added: &[ItemId],
) -> Vec<ItemId> {
    let mut out = prev.to_vec();
    for id in added {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    out
}

pub(super) fn gtk_label(text: &str) -> relm4::gtk::Label {
    relm4::gtk::Label::new(Some(text))
}

#[cfg(test)]
mod tests {
    use ttfm::types::ItemId;
    use ttfm::{Item, ItemKind};

    use super::{merge_selection_ids, missing_item_ids};
    use crate::model::query::QueryBar;

    #[test]
    fn missing_and_merge_selection_ids_dedup_and_preserve_order() {
        let loaded = vec![
            Item::new_empty(ItemId::Stored(1), ItemKind::File),
            Item::new_empty(ItemId::Stored(2), ItemKind::File),
        ];
        let wanted = [
            ItemId::Stored(2),
            ItemId::Stored(3),
            ItemId::Stored(3),
            ItemId::Stored(4),
        ];
        assert_eq!(
            missing_item_ids(&loaded, &wanted),
            vec![ItemId::Stored(3), ItemId::Stored(4)]
        );
        assert!(missing_item_ids(&loaded, &[ItemId::Stored(1)]).is_empty());

        let merged = merge_selection_ids(
            &[ItemId::Stored(1), ItemId::Stored(2)],
            &[ItemId::Stored(2), ItemId::Stored(3), ItemId::Stored(4)],
        );
        assert_eq!(
            merged,
            vec![
                ItemId::Stored(1),
                ItemId::Stored(2),
                ItemId::Stored(3),
                ItemId::Stored(4),
            ]
        );

        let bar = QueryBar::new("project:alpha");
        let next = bar.appended_chain_with("|", &["item_id:3".into()]);
        assert_eq!(next, "project:alpha | item_id:3");
    }
}
