use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use crate::domain::tags::{
    can_delete_library_tag, can_delete_library_type, can_untag, is_editable,
    tag_definition_query, type_definition_query,
};
use crate::query_bar::QueryFunc;
use crate::stage::StageId;

pub const UNKNOWN_FAVORITE: &str = "ドロップされたお気に入りが見つかりません";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Block(usize),
    Staged(StageId),
    CutType(u64),
    Inspector,
    Library,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DefDragItem {
    Tag { id: ItemId, tag: TypedTag },
    Type { id: ItemId, tag_type: TagType },
}

impl DefDragItem {
    pub fn id(&self) -> ItemId {
        match self {
            Self::Tag { id, .. } | Self::Type { id, .. } => *id,
        }
    }

    pub fn def_query(&self) -> String {
        match self {
            Self::Tag { tag, .. } => tag_definition_query(tag),
            Self::Type { tag_type, .. } => type_definition_query(tag_type),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DropItemTarget {
    Normal(ItemId),
    TagDef { id: ItemId, tag: TypedTag },
    TypeDef { id: ItemId, tag_type: TagType },
}

impl DropItemTarget {
    pub fn def_query(&self) -> Option<String> {
        match self {
            Self::Normal(_) => None,
            Self::TagDef { tag, .. } => Some(tag_definition_query(tag)),
            Self::TypeDef { tag_type, .. } => {
                Some(type_definition_query(tag_type))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Items(Vec<ItemId>),
    DefItems(Vec<DefDragItem>),
    StagedItems(StageId, Vec<ItemId>),
    Tag(TypedTag, Origin),
    Tags(Vec<TypedTag>, Origin),
    Type(TagType, Origin),
    Types(Vec<TagType>, Origin),
    Query(String),
    Operand(String),
    CutOperand(String, u64),
    Func(QueryFunc),
    Favorite(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Zone {
    Stage,
    StageItems {
        stage_id: StageId,
        ids: Vec<ItemId>,
    },
    Trash,
    Home,
    Pinned(Option<usize>),
    Favorites,
    Side,
    SideAt {
        ordered_types: Vec<TagType>,
        insert_before: usize,
    },
    SideTagAt {
        ordered_tags: Vec<TypedTag>,
        insert_before: usize,
    },
    SideSelected,
    SideTypeTab,
    SideFuncButton(QueryFunc),
    SideFinder,
    Query,
    QueryInsert(usize),
    QueryBlock(usize),
    Center,
    Item(DropItemTarget),
    Chip(TypedTag, Origin),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SideTagAction {
    Attach(Vec<TypedTag>),
    Untag(Vec<TypedTag>),
    Ignore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachTarget {
    Explicit(Vec<ItemId>),
    Center,
    Drag(ItemId),
    Inspector,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DropAction {
    DeleteItems(Vec<ItemId>),
    Unstage(StageId),
    DeleteBlock(usize),
    RemoveCut(u64),
    RemoveInspectorTags(Vec<TypedTag>),
    UntagAndReorderType {
        tags: Vec<TypedTag>,
        ordered_types: Vec<TagType>,
        insert_before: usize,
    },
    UntagAndReorderTag {
        tags: Vec<TypedTag>,
        ordered_tags: Vec<TypedTag>,
        insert_before: usize,
    },
    DeleteLibraryTags(Vec<TypedTag>),
    DeleteLibraryTypes(Vec<TagType>),
    StageItems(Vec<ItemId>),
    PromoteStage(StageId),
    StageTags {
        tags: Vec<TypedTag>,
        from_stack: bool,
    },
    StageTypes {
        types: Vec<TagType>,
        from_stack: bool,
    },
    SetHome(String),
    PinFavorite {
        index: usize,
        slot: Option<usize>,
    },
    RegisterFavorite {
        query: String,
        slot: Option<usize>,
    },
    UnpinFavorite(usize),
    SetQuery(String),
    AppendQueryOperands {
        operands: Vec<String>,
        consume_func: bool,
    },
    AppendQueryIds(Vec<ItemId>),
    InsertQueryOperands {
        index: usize,
        operands: Vec<String>,
        consume_func: bool,
    },
    InsertQueryIds {
        index: usize,
        ids: Vec<ItemId>,
    },
    ApplyFuncToBlock {
        index: usize,
        func: QueryFunc,
    },
    ApplyQueryToItems(Vec<ItemId>),
    AttachTags {
        target: AttachTarget,
        tags: Vec<TypedTag>,
    },
    AttachTagsToDef {
        target: DropItemTarget,
        tags: Vec<TypedTag>,
    },
    DecalItems {
        from: Vec<ItemId>,
        to: ItemId,
    },
    DecalItemList {
        from: Vec<ItemId>,
        to: Vec<ItemId>,
    },
    DecalDefs {
        from: Vec<DefDragItem>,
        to: DropItemTarget,
    },
    AddCutTypes(Vec<TagType>),
    AddCutOperand {
        expr: String,
    },
    ApplyFinderFilter(String),
    Noop,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropResolution {
    pub action: DropAction,
    pub demote_stage: Option<StageId>,
    pub remove_cut: Option<u64>,
    pub clear_finder: bool,
}

fn def_items_editable_tags(defs: &[DefDragItem]) -> Option<Vec<TypedTag>> {
    if defs.is_empty() {
        return None;
    }
    let mut tags = Vec::with_capacity(defs.len());
    for def in defs {
        let DefDragItem::Tag { tag, .. } = def else {
            return None;
        };
        if !is_editable(&tag.tag_type()) {
            return None;
        }
        tags.push(tag.clone());
    }
    Some(tags)
}

fn def_items_tag_types(defs: &[DefDragItem]) -> Option<Vec<TagType>> {
    let mut types = Vec::new();
    for def in defs {
        let DefDragItem::Tag { tag, .. } = def else {
            return None;
        };
        let kind = tag.tag_type();
        if !types.contains(&kind) {
            types.push(kind);
        }
    }
    (!types.is_empty()).then_some(types)
}

fn can_decal_defs(defs: &[DefDragItem], target_id: ItemId) -> bool {
    target_id.is_stored()
        && !defs.is_empty()
        && defs
            .iter()
            .all(|d| d.id().is_stored() && d.id() != target_id)
}

fn can_accept_item_drop(payload: &Payload, target: &DropItemTarget) -> bool {
    match target {
        DropItemTarget::Normal(target_id) => match payload {
            Payload::Items(ids) | Payload::StagedItems(_, ids) => {
                !ids.is_empty() && !ids.contains(target_id)
            }
            Payload::DefItems(defs) => def_items_editable_tags(defs).is_some(),
            Payload::Query(_) | Payload::Favorite(_) => true,
            Payload::Tag(t, _) => is_editable(&t.tag_type()),
            Payload::Tags(ts, _) => tags_editable(ts),
            Payload::Type(..)
            | Payload::Types(..)
            | Payload::Operand(_)
            | Payload::CutOperand(_, _)
            | Payload::Func(_) => false,
        },
        DropItemTarget::TagDef { id, tag } => match payload {
            Payload::Items(ids) | Payload::StagedItems(_, ids) => {
                !ids.is_empty() && is_editable(&tag.tag_type())
            }
            Payload::DefItems(defs) => can_decal_defs(defs, *id),
            Payload::Tag(t, _) => id.is_stored() && is_editable(&t.tag_type()),
            Payload::Tags(ts, _) => id.is_stored() && tags_editable(ts),
            Payload::Query(_) | Payload::Favorite(_) => true,
            _ => false,
        },
        DropItemTarget::TypeDef { id, .. } => match payload {
            Payload::DefItems(defs) => can_decal_defs(defs, *id),
            Payload::Tag(t, _) => id.is_stored() && is_editable(&t.tag_type()),
            Payload::Tags(ts, _) => id.is_stored() && tags_editable(ts),
            Payload::Query(_) | Payload::Favorite(_) => true,
            _ => false,
        },
    }
}

pub fn extract_cut_types(payload: &Payload) -> Option<Vec<TagType>> {
    match payload {
        Payload::Tag(tag, _) => Some(vec![tag.tag_type()]),
        Payload::Tags(tags, _) => {
            let mut types = Vec::new();
            for tag in tags {
                let kind = tag.tag_type();
                if !types.contains(&kind) {
                    types.push(kind);
                }
            }
            (!types.is_empty()).then_some(types)
        }
        Payload::DefItems(defs) => def_items_tag_types(defs),
        _ => None,
    }
}

#[cfg(test)]
pub fn type_tab_preview_text(payload: &Payload) -> Option<String> {
    let types = extract_cut_types(payload)?;
    match types.as_slice() {
        [only] => Some(format!("{only}:")),
        [first, rest @ ..] => Some(format!("{first}: (+{})", rest.len())),
        [] => None,
    }
}

fn tags_editable(tags: &[TypedTag]) -> bool {
    !tags.is_empty() && tags.iter().all(|tag| is_editable(&tag.tag_type()))
}

fn tags_untaggable(tags: &[TypedTag]) -> bool {
    !tags.is_empty() && tags.iter().all(|tag| can_untag(&tag.tag_type()))
}

fn can_accept_stage_items_drop(
    payload: &Payload,
    stage_id: StageId,
    ids: &[ItemId],
) -> bool {
    if ids.is_empty() {
        return false;
    }
    match payload {
        Payload::Items(from) => {
            !from.is_empty() && ids.iter().any(|id| !from.contains(id))
        }
        Payload::StagedItems(src_stage, from) => {
            *src_stage != stage_id
                && !from.is_empty()
                && ids.iter().any(|id| !from.contains(id))
        }
        Payload::DefItems(defs) => def_items_editable_tags(defs).is_some(),
        Payload::Query(_) | Payload::Favorite(_) => true,
        Payload::Tag(t, _) => is_editable(&t.tag_type()),
        Payload::Tags(ts, _) => tags_editable(ts),
        Payload::Type(..)
        | Payload::Types(..)
        | Payload::Operand(_)
        | Payload::CutOperand(_, _)
        | Payload::Func(_) => false,
    }
}

pub fn can_accept_drop(payload: &Payload, zone: &Zone, focused: bool) -> bool {
    match zone {
        Zone::StageItems { stage_id, ids } => {
            can_accept_stage_items_drop(payload, *stage_id, ids)
        }
        Zone::Chip(tag, _) => {
            matches!(payload, Payload::Items(_) | Payload::StagedItems(_, _))
                && is_editable(&tag.tag_type())
        }
        Zone::SideSelected => {
            focused
                && match payload {
                    Payload::Tag(t, o) if *o != Origin::Inspector => {
                        is_editable(&t.tag_type())
                    }
                    Payload::Tags(ts, o) if *o != Origin::Inspector => {
                        tags_editable(ts)
                    }
                    Payload::DefItems(defs) => {
                        def_items_editable_tags(defs).is_some()
                    }
                    _ => false,
                }
        }
        Zone::Side | Zone::SideAt { .. } | Zone::SideTagAt { .. } => {
            focused
                && match payload {
                    Payload::Tag(t, Origin::Inspector) => {
                        can_untag(&t.tag_type())
                    }
                    Payload::Tags(ts, Origin::Inspector) => tags_untaggable(ts),
                    _ => false,
                }
        }
        Zone::SideTypeTab => extract_cut_types(payload).is_some(),
        Zone::SideFuncButton(func) => {
            *func != QueryFunc::Id
                && matches!(
                    payload,
                    Payload::Tag(..)
                        | Payload::Tags(..)
                        | Payload::Type(..)
                        | Payload::Types(..)
                )
        }
        Zone::SideFinder => {
            matches!(payload, Payload::Tag(..) | Payload::Type(..))
        }
        Zone::Trash => match payload {
            Payload::Items(_)
            | Payload::StagedItems(_, _)
            | Payload::Tag(_, Origin::Staged(_) | Origin::Block(_))
            | Payload::Tags(_, Origin::Staged(_))
            | Payload::Type(
                _,
                Origin::Staged(_) | Origin::Block(_) | Origin::CutType(_),
            )
            | Payload::Types(_, Origin::Staged(_) | Origin::CutType(_))
            | Payload::CutOperand(_, _) => true,
            Payload::DefItems(defs) => {
                !defs.is_empty() && defs.iter().all(|d| d.id().is_stored())
            }
            Payload::Tag(t, Origin::Library) => can_delete_library_tag(t),
            Payload::Tags(ts, Origin::Library) => {
                !ts.is_empty() && ts.iter().all(can_delete_library_tag)
            }
            Payload::Type(ty, Origin::Library) => can_delete_library_type(ty),
            Payload::Types(tys, Origin::Library) => {
                !tys.is_empty() && tys.iter().all(can_delete_library_type)
            }
            Payload::Tag(t, Origin::Inspector) => {
                focused && can_untag(&t.tag_type())
            }
            Payload::Tags(ts, Origin::Inspector) => {
                focused && tags_untaggable(ts)
            }
            _ => false,
        },
        Zone::Item(target) => can_accept_item_drop(payload, target),
        Zone::Center => match payload {
            Payload::Items(_)
            | Payload::StagedItems(_, _)
            | Payload::Query(_)
            | Payload::Favorite(_) => true,
            Payload::DefItems(defs) => def_items_editable_tags(defs).is_some(),
            Payload::Tag(t, _) => is_editable(&t.tag_type()),
            Payload::Tags(ts, _) => tags_editable(ts),
            Payload::Type(..)
            | Payload::Types(..)
            | Payload::Operand(_)
            | Payload::CutOperand(_, _)
            | Payload::Func(_) => false,
        },
        Zone::Stage => matches!(
            payload,
            Payload::Items(_)
                | Payload::DefItems(_)
                | Payload::StagedItems(_, _)
                | Payload::Tag(..)
                | Payload::Tags(..)
                | Payload::Type(..)
                | Payload::Types(..)
        ),
        Zone::Query | Zone::QueryInsert(_) => {
            !focused && !matches!(payload, Payload::Func(_))
        }
        Zone::QueryBlock(_) => {
            !focused
                && matches!(payload, Payload::Func(f) if *f != QueryFunc::Id)
        }
        Zone::Home | Zone::Pinned(_) | Zone::Favorites => {
            !matches!(payload, Payload::Func(_))
        }
    }
}

pub fn staged_payload_id(payload: &Payload) -> Option<StageId> {
    match payload {
        Payload::StagedItems(id, _) => Some(*id),
        Payload::Tag(_, Origin::Staged(id))
        | Payload::Tags(_, Origin::Staged(id))
        | Payload::Type(_, Origin::Staged(id))
        | Payload::Types(_, Origin::Staged(id)) => Some(*id),
        _ => None,
    }
}

pub fn cut_type_payload_id(payload: &Payload) -> Option<u64> {
    match payload {
        Payload::Type(_, Origin::CutType(id))
        | Payload::Types(_, Origin::CutType(id))
        | Payload::CutOperand(_, id) => Some(*id),
        _ => None,
    }
}

pub fn should_auto_demote_stage_drop(zone: &Zone) -> bool {
    !matches!(zone, Zone::Stage | Zone::Trash)
}

pub fn should_auto_clear_finder_drop(zone: &Zone) -> bool {
    !matches!(
        zone,
        Zone::Side
            | Zone::SideAt { .. }
            | Zone::SideTagAt { .. }
            | Zone::SideSelected
            | Zone::SideTypeTab
            | Zone::SideFuncButton(_)
            | Zone::SideFinder
            | Zone::Chip(..)
    )
}

/// Resolve right-pane finder drops to a single filter query string.
pub fn side_filter_drop_target(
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
pub fn side_tag_drop_action(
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

/// Return item IDs from `wanted` not present in `loaded`, preserving order.
pub fn missing_item_ids(
    loaded: &[ttfm::Item],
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

/// Append IDs from `added` to `prev`, skipping duplicates.
pub fn merge_selection_ids(prev: &[ItemId], added: &[ItemId]) -> Vec<ItemId> {
    let mut out = prev.to_vec();
    for id in added {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    out
}

mod drop_plan;
mod resolve;

#[cfg(test)]
pub use self::drop_plan::Branch;
pub use self::drop_plan::{drop_branches, merged};
#[cfg(test)]
pub use self::resolve::payload_query_with;
pub use self::resolve::resolve_drop;

#[cfg(test)]
mod tests;
