use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use super::query::QueryFunc;
use super::stage::{tags_query, StageId};
use super::tags::{
    can_delete_library_tag, can_delete_library_type, can_untag, id_query,
    is_editable, tag_definition_query, tag_text, type_definition_query,
};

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
    StageItems { stage_id: StageId, ids: Vec<ItemId> },
    Trash,
    Home,
    Pinned(Option<usize>),
    Favorites,
    Side,
    SideSelected,
    SideTypeTab,
    SideFuncButton(QueryFunc),
    SideFinder,
    Query,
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
        Zone::Side => {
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
        Zone::Query => !focused && !matches!(payload, Payload::Func(_)),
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

pub fn payload_query_with(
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
        Payload::DefItems(defs) => defs
            .iter()
            .map(DefDragItem::def_query)
            .collect::<Vec<_>>()
            .join(" | "),
    };
    Some(query)
}

fn recall_payload(
    payload: Payload,
    zone: &Zone,
    favorite_query: &impl Fn(usize) -> Option<String>,
) -> Payload {
    let keeps = matches!(zone, Zone::Pinned(_) | Zone::Favorites);
    let Payload::Favorite(index) = payload else {
        return payload;
    };
    match favorite_query(index) {
        Some(query) if !keeps => Payload::Query(query),
        _ => payload,
    }
}

fn resolve_trash_drop(payload: Payload) -> Result<DropAction, &'static str> {
    match payload {
        Payload::Items(ids) => Ok(DropAction::DeleteItems(ids)),
        Payload::DefItems(defs) => {
            let ids: Vec<ItemId> = defs
                .iter()
                .map(DefDragItem::id)
                .filter(ItemId::is_stored)
                .collect();
            if ids.is_empty() {
                Err("選択された項目は削除できません")
            } else {
                Ok(DropAction::DeleteItems(ids))
            }
        }
        Payload::StagedItems(id, _)
        | Payload::Tag(_, Origin::Staged(id))
        | Payload::Tags(_, Origin::Staged(id))
        | Payload::Type(_, Origin::Staged(id))
        | Payload::Types(_, Origin::Staged(id)) => Ok(DropAction::Unstage(id)),
        Payload::Tag(_, Origin::Block(index))
        | Payload::Type(_, Origin::Block(index)) => {
            Ok(DropAction::DeleteBlock(index))
        }
        Payload::Type(_, Origin::CutType(id))
        | Payload::Types(_, Origin::CutType(id))
        | Payload::CutOperand(_, id) => Ok(DropAction::RemoveCut(id)),
        Payload::Tag(tag, Origin::Inspector) => {
            Ok(DropAction::RemoveInspectorTags(vec![tag]))
        }
        Payload::Tags(tags, Origin::Inspector) => {
            Ok(DropAction::RemoveInspectorTags(tags))
        }
        Payload::Tag(tag, Origin::Library) => {
            Ok(DropAction::DeleteLibraryTags(vec![tag]))
        }
        Payload::Tags(tags, Origin::Library) => {
            Ok(DropAction::DeleteLibraryTags(tags))
        }
        Payload::Type(tag_type, Origin::Library) => {
            Ok(DropAction::DeleteLibraryTypes(vec![tag_type]))
        }
        Payload::Types(types, Origin::Library) => {
            Ok(DropAction::DeleteLibraryTypes(types))
        }
        Payload::Tag(..)
        | Payload::Tags(..)
        | Payload::Type(..)
        | Payload::Types(..)
        | Payload::Query(_)
        | Payload::Operand(_)
        | Payload::Func(_)
        | Payload::Favorite(_) => Err("選択された項目は削除できません"),
    }
}

fn resolve_stage_drop(payload: Payload) -> DropAction {
    match payload {
        Payload::Items(ids) => DropAction::StageItems(ids),
        Payload::DefItems(defs) => {
            let tags: Vec<TypedTag> = defs
                .iter()
                .filter_map(|d| match d {
                    DefDragItem::Tag { tag, .. } => Some(tag.clone()),
                    DefDragItem::Type { .. } => None,
                })
                .collect();
            if tags.len() == defs.len() && !tags.is_empty() {
                return DropAction::StageTags {
                    tags,
                    from_stack: false,
                };
            }
            let types: Vec<TagType> = defs
                .iter()
                .filter_map(|d| match d {
                    DefDragItem::Type { tag_type, .. } => {
                        Some(tag_type.clone())
                    }
                    DefDragItem::Tag { .. } => None,
                })
                .collect();
            if types.len() == defs.len() && !types.is_empty() {
                return DropAction::StageTypes {
                    types,
                    from_stack: false,
                };
            }
            let ids: Vec<ItemId> = defs
                .iter()
                .map(DefDragItem::id)
                .filter(ItemId::is_stored)
                .collect();
            if ids.is_empty() {
                DropAction::Noop
            } else {
                DropAction::StageItems(ids)
            }
        }
        Payload::StagedItems(id, _)
        | Payload::Tag(_, Origin::Staged(id))
        | Payload::Tags(_, Origin::Staged(id))
        | Payload::Type(_, Origin::Staged(id))
        | Payload::Types(_, Origin::Staged(id)) => DropAction::PromoteStage(id),
        Payload::Tag(tag, _) => DropAction::StageTags {
            tags: vec![tag],
            from_stack: false,
        },
        Payload::Tags(tags, _) => DropAction::StageTags {
            tags,
            from_stack: true,
        },
        Payload::Type(tag_type, _) => DropAction::StageTypes {
            types: vec![tag_type],
            from_stack: false,
        },
        Payload::Types(types, _) => DropAction::StageTypes {
            types,
            from_stack: true,
        },
        Payload::Query(_)
        | Payload::Operand(_)
        | Payload::CutOperand(_, _)
        | Payload::Func(_)
        | Payload::Favorite(_) => DropAction::Noop,
    }
}

fn resolve_query_drop(payload: Payload) -> Result<DropAction, &'static str> {
    match payload {
        Payload::Tag(tag, _) => Ok(DropAction::AppendQueryOperands {
            operands: vec![tag_text(&tag)],
            consume_func: false,
        }),
        Payload::Tags(tags, _) => Ok(DropAction::AppendQueryOperands {
            operands: tags.iter().map(tag_text).collect(),
            consume_func: false,
        }),
        Payload::Type(tag_type, _) => Ok(DropAction::AppendQueryOperands {
            operands: vec![format!("{tag_type}:")],
            consume_func: false,
        }),
        Payload::Types(types, _) => Ok(DropAction::AppendQueryOperands {
            operands: types.iter().map(|t| format!("{t}:")).collect(),
            consume_func: false,
        }),
        Payload::Query(query) => Ok(DropAction::SetQuery(query)),
        Payload::Operand(operand) | Payload::CutOperand(operand, _) => {
            Ok(DropAction::AppendQueryOperands {
                operands: vec![operand],
                consume_func: true,
            })
        }
        Payload::Func(_) => Ok(DropAction::Noop),
        Payload::Favorite(_) => Err(UNKNOWN_FAVORITE),
        Payload::Items(ids) | Payload::StagedItems(_, ids) => {
            Ok(DropAction::AppendQueryIds(ids))
        }
        Payload::DefItems(defs) => Ok(DropAction::AppendQueryOperands {
            operands: defs.iter().map(DefDragItem::def_query).collect(),
            consume_func: false,
        }),
    }
}

fn resolve_items_drop(
    payload: Payload,
    target: AttachTarget,
) -> Result<DropAction, &'static str> {
    match payload {
        Payload::Items(ids) | Payload::StagedItems(_, ids) => {
            Ok(DropAction::ApplyQueryToItems(ids))
        }
        Payload::DefItems(defs) => match def_items_editable_tags(&defs) {
            Some(tags) => Ok(DropAction::AttachTags { target, tags }),
            None => Err("Type はアイテムに付与できません"),
        },
        Payload::Tag(tag, _) => Ok(DropAction::AttachTags {
            target,
            tags: vec![tag],
        }),
        Payload::Tags(tags, _) => Ok(DropAction::AttachTags { target, tags }),
        Payload::Type(..) | Payload::Types(..) => {
            Err("Type はアイテムに付与できません")
        }
        Payload::Query(query) => Ok(DropAction::SetQuery(query)),
        Payload::Operand(_) | Payload::CutOperand(_, _) | Payload::Func(_) => {
            Ok(DropAction::Noop)
        }
        Payload::Favorite(_) => Err(UNKNOWN_FAVORITE),
    }
}

fn resolve_item_target_drop(
    payload: Payload,
    target: DropItemTarget,
) -> Result<DropAction, &'static str> {
    match target {
        DropItemTarget::Normal(target_id) => match payload {
            Payload::Items(ids) | Payload::StagedItems(_, ids) => {
                if ids.is_empty() || ids.contains(&target_id) {
                    return Err("同じアイテムへはコピーできません");
                }
                Ok(DropAction::DecalItems {
                    from: ids,
                    to: target_id,
                })
            }
            other => resolve_items_drop(other, AttachTarget::Drag(target_id)),
        },
        DropItemTarget::TagDef { id, tag } => match payload {
            Payload::Items(ids) | Payload::StagedItems(_, ids) => {
                if ids.is_empty() || !is_editable(&tag.tag_type()) {
                    return Err("システム管理タグは付与できません");
                }
                Ok(DropAction::AttachTags {
                    target: AttachTarget::Explicit(ids),
                    tags: vec![tag],
                })
            }
            Payload::DefItems(defs) => {
                if !can_decal_defs(&defs, id) {
                    return Err("定義アイテムへコピーできません");
                }
                Ok(DropAction::DecalDefs {
                    from: defs,
                    to: DropItemTarget::TagDef { id, tag },
                })
            }
            Payload::Tag(t, _) if id.is_stored() => {
                Ok(DropAction::AttachTagsToDef {
                    target: DropItemTarget::TagDef { id, tag },
                    tags: vec![t],
                })
            }
            Payload::Tags(ts, _) if id.is_stored() => {
                Ok(DropAction::AttachTagsToDef {
                    target: DropItemTarget::TagDef { id, tag },
                    tags: ts,
                })
            }
            Payload::Query(query) => Ok(DropAction::SetQuery(query)),
            Payload::Favorite(_) => Err(UNKNOWN_FAVORITE),
            _ => Err("この項目はドロップできません"),
        },
        DropItemTarget::TypeDef { id, tag_type } => match payload {
            Payload::Items(_) | Payload::StagedItems(_, _) => {
                Err("Type はアイテムに付与できません")
            }
            Payload::DefItems(defs) => {
                if !can_decal_defs(&defs, id) {
                    return Err("定義アイテムへコピーできません");
                }
                Ok(DropAction::DecalDefs {
                    from: defs,
                    to: DropItemTarget::TypeDef { id, tag_type },
                })
            }
            Payload::Tag(t, _) if id.is_stored() => {
                Ok(DropAction::AttachTagsToDef {
                    target: DropItemTarget::TypeDef { id, tag_type },
                    tags: vec![t],
                })
            }
            Payload::Tags(ts, _) if id.is_stored() => {
                Ok(DropAction::AttachTagsToDef {
                    target: DropItemTarget::TypeDef { id, tag_type },
                    tags: ts,
                })
            }
            Payload::Query(query) => Ok(DropAction::SetQuery(query)),
            Payload::Favorite(_) => Err(UNKNOWN_FAVORITE),
            _ => Err("この項目はドロップできません"),
        },
    }
}

fn resolve_side_drop(
    payload: Payload,
    in_selected: bool,
) -> Result<DropAction, &'static str> {
    if let Some(action) = side_tag_drop_action(&payload, in_selected) {
        return Ok(match action {
            SideTagAction::Attach(tags) => DropAction::AttachTags {
                target: AttachTarget::Inspector,
                tags,
            },
            SideTagAction::Untag(tags) => DropAction::RemoveInspectorTags(tags),
            SideTagAction::Ignore => DropAction::Noop,
        });
    }
    match payload {
        Payload::Type(..)
        | Payload::Types(..)
        | Payload::Query(_)
        | Payload::Operand(_)
        | Payload::CutOperand(_, _)
        | Payload::Func(_)
        | Payload::Favorite(_) => Ok(DropAction::Noop),
        other => resolve_items_drop(other, AttachTarget::Inspector),
    }
}

fn resolve_side_func_drop(payload: &Payload, func: QueryFunc) -> DropAction {
    if func == QueryFunc::Id {
        return DropAction::Noop;
    }
    let expr = match payload {
        Payload::Tag(tag, _) => Some(tag_text(tag)),
        Payload::Tags(tags, _) if !tags.is_empty() => Some(tags_query(tags)),
        Payload::Type(ty, _) => Some(format!("{ty}:")),
        Payload::Types(tys, _) if !tys.is_empty() => Some(
            tys.iter()
                .map(|t| format!("{t}:"))
                .collect::<Vec<_>>()
                .join(" | "),
        ),
        _ => None,
    };
    match expr {
        Some(raw) => DropAction::AddCutOperand {
            expr: func.apply(&raw),
        },
        None => DropAction::Noop,
    }
}

fn resolve_stage_items_drop(
    payload: Payload,
    stage_id: StageId,
    ids: Vec<ItemId>,
) -> Result<DropAction, &'static str> {
    if ids.is_empty() {
        return Err("コピー先のアイテムがありません");
    }
    match payload {
        Payload::StagedItems(src_stage, _) if src_stage == stage_id => {
            Err("同じアイテムへはコピーできません")
        }
        Payload::Items(from) | Payload::StagedItems(_, from) => {
            let to: Vec<ItemId> =
                ids.into_iter().filter(|id| !from.contains(id)).collect();
            if from.is_empty() || to.is_empty() {
                return Err("同じアイテムへはコピーできません");
            }
            Ok(DropAction::DecalItemList { from, to })
        }
        other => resolve_items_drop(other, AttachTarget::Explicit(ids)),
    }
}

/// Resolve any `(Payload, Zone)` drop into a pure action and post-drop effects.
pub fn resolve_drop(
    payload: Payload,
    zone: &Zone,
    side_func: QueryFunc,
    favorite_query: impl Fn(usize) -> Option<String>,
) -> Result<DropResolution, &'static str> {
    let payload = recall_payload(payload, zone, &favorite_query);
    let demote_stage = should_auto_demote_stage_drop(zone)
        .then(|| staged_payload_id(&payload))
        .flatten();
    let remove_cut = cut_type_payload_id(&payload);
    let clear_finder = should_auto_clear_finder_drop(zone);

    let action = match zone {
        Zone::Trash => resolve_trash_drop(payload)?,
        Zone::Stage => resolve_stage_drop(payload),
        Zone::StageItems { stage_id, ids } => {
            resolve_stage_items_drop(payload, *stage_id, ids.clone())?
        }
        Zone::Home => {
            let query = payload_query_with(&payload, &favorite_query)
                .ok_or(UNKNOWN_FAVORITE)?;
            DropAction::SetHome(query)
        }
        Zone::Pinned(slot) => {
            let slot = Some(slot.unwrap_or(usize::MAX));
            if let Payload::Favorite(index) = payload {
                DropAction::PinFavorite { index, slot }
            } else {
                let query = payload_query_with(&payload, &favorite_query)
                    .ok_or(UNKNOWN_FAVORITE)?;
                DropAction::RegisterFavorite { query, slot }
            }
        }
        Zone::Favorites => {
            if let Payload::Favorite(index) = payload {
                DropAction::UnpinFavorite(index)
            } else {
                let query = payload_query_with(&payload, &favorite_query)
                    .ok_or(UNKNOWN_FAVORITE)?;
                DropAction::RegisterFavorite { query, slot: None }
            }
        }
        Zone::Query => resolve_query_drop(payload)?,
        Zone::QueryBlock(index) => match payload {
            Payload::Func(func) => DropAction::ApplyFuncToBlock {
                index: *index,
                func,
            },
            _ => DropAction::Noop,
        },
        Zone::Center => resolve_items_drop(payload, AttachTarget::Center)?,
        Zone::Item(target) => {
            resolve_item_target_drop(payload, target.clone())?
        }
        Zone::Side => resolve_side_drop(payload, false)?,
        Zone::SideSelected => resolve_side_drop(payload, true)?,
        Zone::SideTypeTab => match extract_cut_types(&payload) {
            Some(types) => DropAction::AddCutTypes(types),
            None => DropAction::Noop,
        },
        Zone::SideFuncButton(_) => resolve_side_func_drop(&payload, side_func),
        Zone::SideFinder => match side_filter_drop_target(&payload, zone) {
            Some(query) => DropAction::ApplyFinderFilter(query),
            None => DropAction::Noop,
        },
        Zone::Chip(tag, origin) => match payload {
            Payload::Items(ids) | Payload::StagedItems(_, ids) => {
                DropAction::AttachTags {
                    target: AttachTarget::Explicit(ids),
                    tags: vec![tag.clone()],
                }
            }
            other => resolve_side_drop(other, *origin == Origin::Inspector)?,
        },
    };

    Ok(DropResolution {
        action,
        demote_stage,
        remove_cut,
        clear_finder,
    })
}

#[cfg(test)]
mod tests {
    use ttfm::types::ItemId;
    use ttfm::TagType;

    use super::{
        can_accept_drop, cut_type_payload_id, extract_cut_types,
        payload_query_with, resolve_drop, should_auto_clear_finder_drop,
        should_auto_demote_stage_drop, side_filter_drop_target,
        side_tag_drop_action, staged_payload_id, type_tab_preview_text,
        AttachTarget, DefDragItem, DropAction, DropItemTarget, Origin, Payload,
        SideTagAction, Zone, UNKNOWN_FAVORITE,
    };
    use crate::model::query::QueryFunc;
    use crate::model::tags::parse_tag;

    #[test]
    fn resolve_drop_plans_actions_and_post_effects() {
        let proj = parse_tag("project:selector").unwrap();
        let todo = parse_tag("status:todo").unwrap();
        let status_ty = TagType::from("status");

        let fav_to_center = resolve_drop(
            Payload::Favorite(0),
            &Zone::Center,
            QueryFunc::Id,
            |idx| (idx == 0).then(|| "status:todo".into()),
        )
        .unwrap();
        assert_eq!(
            fav_to_center.action,
            DropAction::SetQuery("status:todo".into())
        );
        assert!(fav_to_center.clear_finder);

        let fav_to_pin = resolve_drop(
            Payload::Favorite(0),
            &Zone::Pinned(None),
            QueryFunc::Id,
            |_| Some("status:todo".into()),
        )
        .unwrap();
        assert_eq!(
            fav_to_pin.action,
            DropAction::PinFavorite {
                index: 0,
                slot: Some(usize::MAX),
            }
        );

        let staged_tag = Payload::Tag(proj.clone(), Origin::Staged(7));
        let staged_to_selected = resolve_drop(
            staged_tag,
            &Zone::SideSelected,
            QueryFunc::Id,
            |_| None,
        )
        .unwrap();
        assert_eq!(
            staged_to_selected.action,
            DropAction::AttachTags {
                target: AttachTarget::Inspector,
                tags: vec![proj.clone()],
            }
        );
        assert_eq!(staged_to_selected.demote_stage, Some(7));
        assert!(!staged_to_selected.clear_finder);

        let func_drop = resolve_drop(
            Payload::Tags(vec![proj.clone(), todo.clone()], Origin::Library),
            &Zone::SideFuncButton(QueryFunc::Count),
            QueryFunc::Count,
            |_| None,
        )
        .unwrap();
        assert_eq!(
            func_drop.action,
            DropAction::AddCutOperand {
                expr: "count(project:selector & status:todo)".into(),
            }
        );
        assert!(!func_drop.clear_finder);

        let cut_to_query = resolve_drop(
            Payload::CutOperand("count(status:)".into(), 12),
            &Zone::Query,
            QueryFunc::Id,
            |_| None,
        )
        .unwrap();
        assert_eq!(
            cut_to_query.action,
            DropAction::AppendQueryOperands {
                operands: vec!["count(status:)".into()],
                consume_func: true,
            }
        );
        assert_eq!(cut_to_query.remove_cut, Some(12));
        assert!(cut_to_query.clear_finder);

        let type_err = resolve_drop(
            Payload::Type(status_ty, Origin::Library),
            &Zone::Center,
            QueryFunc::Id,
            |_| None,
        );
        assert_eq!(type_err, Err("Type はアイテムに付与できません"));

        let missing_fav = resolve_drop(
            Payload::Favorite(9),
            &Zone::Home,
            QueryFunc::Id,
            |_| None,
        );
        assert_eq!(missing_fav, Err(UNKNOWN_FAVORITE));

        let trash_err = resolve_drop(
            Payload::Query("status:todo".into()),
            &Zone::Trash,
            QueryFunc::Id,
            |_| None,
        );
        assert_eq!(trash_err, Err("選択された項目は削除できません"));
    }

    #[test]
    fn can_accept_drop_enforces_zone_payload_and_focus_rules() {
        let proj = parse_tag("project:selector").unwrap();
        let rank = parse_tag("rank:0").unwrap();
        let path = parse_tag("path:/tmp/x").unwrap();
        let item_id = parse_tag("item_id:1").unwrap();
        let size = parse_tag("size:10").unwrap();

        let items = Payload::Items(vec![ItemId::Stored(1)]);
        let staged_items = Payload::StagedItems(1, vec![ItemId::Stored(1)]);
        let lib_proj = Payload::Tag(proj.clone(), Origin::Library);
        let staged_proj = Payload::Tag(proj.clone(), Origin::Staged(1));
        let ins_proj = Payload::Tag(proj.clone(), Origin::Inspector);
        let ins_rank = Payload::Tag(rank, Origin::Inspector);
        let ins_path = Payload::Tag(path, Origin::Inspector);
        let ins_id = Payload::Tag(item_id, Origin::Inspector);
        let ins_size = Payload::Tag(size.clone(), Origin::Inspector);
        let lib_size = Payload::Tag(size.clone(), Origin::Library);
        let lib_many_bad =
            Payload::Tags(vec![proj.clone(), size.clone()], Origin::Library);
        let ins_many_bad =
            Payload::Tags(vec![proj.clone(), size.clone()], Origin::Inspector);
        let block_tag = Payload::Tag(proj.clone(), Origin::Block(0));
        let staged_type =
            Payload::Type(TagType::from("status"), Origin::Staged(2));
        let query = Payload::Query("status:todo".into());
        let operand = Payload::Operand("tag:*".into());
        let fav = Payload::Favorite(0);

        let chip_edit = Zone::Chip(proj.clone(), Origin::Library);
        let chip_ro = Zone::Chip(size, Origin::Inspector);
        assert!(can_accept_drop(&items, &chip_edit, true));
        assert!(can_accept_drop(&staged_items, &chip_edit, false));
        assert!(!can_accept_drop(&lib_proj, &chip_edit, true));
        assert!(!can_accept_drop(&items, &chip_ro, true));

        assert!(can_accept_drop(&lib_proj, &Zone::SideSelected, true));
        assert!(can_accept_drop(&staged_proj, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&lib_proj, &Zone::SideSelected, false));
        assert!(!can_accept_drop(&ins_proj, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&lib_size, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&lib_many_bad, &Zone::SideSelected, true));

        assert!(can_accept_drop(&ins_proj, &Zone::Side, true));
        assert!(can_accept_drop(&ins_rank, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_proj, &Zone::Side, false));
        assert!(can_accept_drop(&ins_path, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_path, &Zone::Side, false));
        assert!(can_accept_drop(&ins_id, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_id, &Zone::Side, false));
        assert!(!can_accept_drop(&ins_size, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_many_bad, &Zone::Side, true));
        assert!(!can_accept_drop(&lib_proj, &Zone::Side, true));

        assert!(can_accept_drop(&items, &Zone::Trash, false));
        assert!(can_accept_drop(&staged_type, &Zone::Trash, false));
        assert!(can_accept_drop(&block_tag, &Zone::Trash, false));
        assert!(can_accept_drop(&ins_proj, &Zone::Trash, true));
        assert!(!can_accept_drop(&ins_proj, &Zone::Trash, false));
        assert!(can_accept_drop(&ins_path, &Zone::Trash, true));
        assert!(!can_accept_drop(&ins_path, &Zone::Trash, false));
        assert!(can_accept_drop(&ins_id, &Zone::Trash, true));
        assert!(!can_accept_drop(&ins_id, &Zone::Trash, false));
        assert!(!can_accept_drop(&ins_size, &Zone::Trash, true));
        assert!(!can_accept_drop(&ins_many_bad, &Zone::Trash, true));
        assert!(can_accept_drop(&lib_proj, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_size, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_many_bad, &Zone::Trash, false));
        assert!(!can_accept_drop(&query, &Zone::Trash, false));
        assert!(!can_accept_drop(&fav, &Zone::Trash, false));

        assert!(can_accept_drop(&items, &Zone::Center, false));
        assert!(can_accept_drop(
            &query,
            &Zone::Item(DropItemTarget::Normal(ItemId::Stored(1))),
            false
        ));
        assert!(can_accept_drop(&lib_proj, &Zone::Center, false));
        assert!(!can_accept_drop(&staged_type, &Zone::Center, false));
        assert!(!can_accept_drop(&operand, &Zone::Center, false));
        assert!(!can_accept_drop(&lib_size, &Zone::Center, false));
        assert!(!can_accept_drop(&lib_many_bad, &Zone::Center, false));

        assert!(can_accept_drop(&items, &Zone::Stage, false));
        assert!(can_accept_drop(&lib_proj, &Zone::Stage, false));
        assert!(can_accept_drop(&staged_type, &Zone::Stage, false));
        assert!(!can_accept_drop(&query, &Zone::Stage, false));
        assert!(!can_accept_drop(&operand, &Zone::Stage, false));
        assert!(!can_accept_drop(&fav, &Zone::Stage, false));

        assert!(can_accept_drop(&lib_proj, &Zone::Query, false));
        assert!(!can_accept_drop(&lib_proj, &Zone::Query, true));
        assert!(can_accept_drop(&lib_proj, &Zone::Home, true));
        assert!(can_accept_drop(&query, &Zone::Pinned(None), true));
        assert!(can_accept_drop(&fav, &Zone::Favorites, true));

        let todo = parse_tag("status:todo").unwrap();
        let done = parse_tag("status:done").unwrap();
        let lib_many_ok =
            Payload::Tags(vec![proj.clone(), todo.clone()], Origin::Library);
        let same_type_many = Payload::Tags(vec![todo, done], Origin::Library);
        let empty_tags = Payload::Tags(Vec::new(), Origin::Library);
        let lib_type = Payload::Type(TagType::from("status"), Origin::Library);
        let cut_type =
            Payload::Type(TagType::from("status"), Origin::CutType(1));
        let many_types = Payload::Types(
            vec![TagType::from("status"), TagType::from("project")],
            Origin::Library,
        );
        let cut_types = Payload::Types(
            vec![TagType::from("status"), TagType::from("project")],
            Origin::CutType(2),
        );
        let lib_rank =
            Payload::Tag(parse_tag("rank:0").unwrap(), Origin::Library);
        let lib_name =
            Payload::Tag(parse_tag("name:foo").unwrap(), Origin::Library);
        let lib_wild =
            Payload::Tag(parse_tag("tag:*").unwrap(), Origin::Library);
        let sys_type_size =
            Payload::Type(TagType::from("size"), Origin::Library);
        let sys_type_name =
            Payload::Type(TagType::from("name"), Origin::Library);
        let sys_type_rank =
            Payload::Type(TagType::from("rank"), Origin::Library);
        let empty_types = Payload::Types(Vec::new(), Origin::Library);

        assert!(can_accept_drop(&cut_type, &Zone::Trash, false));
        assert!(can_accept_drop(&cut_types, &Zone::Trash, false));
        assert!(can_accept_drop(&lib_many_ok, &Zone::Trash, false));
        assert!(can_accept_drop(&lib_type, &Zone::Trash, false));
        assert!(can_accept_drop(&many_types, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_rank, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_name, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_wild, &Zone::Trash, false));
        assert!(!can_accept_drop(&empty_tags, &Zone::Trash, false));
        assert!(!can_accept_drop(&sys_type_size, &Zone::Trash, false));
        assert!(!can_accept_drop(&sys_type_name, &Zone::Trash, false));
        assert!(!can_accept_drop(&sys_type_rank, &Zone::Trash, false));
        assert!(!can_accept_drop(&empty_types, &Zone::Trash, false));

        assert!(can_accept_drop(&lib_proj, &Zone::SideTypeTab, false));
        assert!(can_accept_drop(&ins_proj, &Zone::SideTypeTab, true));
        assert!(can_accept_drop(&lib_many_ok, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&empty_tags, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&lib_type, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&items, &Zone::SideTypeTab, false));

        assert!(can_accept_drop(&lib_proj, &Zone::SideFinder, false));
        assert!(can_accept_drop(&ins_proj, &Zone::SideFinder, true));
        assert!(can_accept_drop(&lib_type, &Zone::SideFinder, false));
        assert!(can_accept_drop(&staged_type, &Zone::SideFinder, true));
        assert!(!can_accept_drop(&lib_many_ok, &Zone::SideFinder, false));
        assert!(!can_accept_drop(&many_types, &Zone::SideFinder, false));
        assert!(!can_accept_drop(&items, &Zone::SideFinder, false));

        assert_eq!(
            extract_cut_types(&lib_proj),
            Some(vec![TagType::from("project")])
        );
        assert_eq!(
            extract_cut_types(&lib_many_ok),
            Some(vec![TagType::from("project"), TagType::from("status")])
        );
        assert_eq!(
            extract_cut_types(&same_type_many),
            Some(vec![TagType::from("status")])
        );
        assert_eq!(extract_cut_types(&empty_tags), None);

        assert_eq!(
            type_tab_preview_text(&lib_proj).as_deref(),
            Some("project:")
        );
        assert_eq!(
            type_tab_preview_text(&lib_many_ok).as_deref(),
            Some("project: (+1)")
        );
        assert_eq!(
            type_tab_preview_text(&same_type_many).as_deref(),
            Some("status:")
        );
        assert_eq!(type_tab_preview_text(&empty_tags), None);
        assert_eq!(type_tab_preview_text(&lib_type), None);
        assert_eq!(type_tab_preview_text(&items), None);

        let fn_sum = Payload::Func(QueryFunc::Sum);
        let fn_id = Payload::Func(QueryFunc::Id);
        let cut_op = Payload::CutOperand("sum(size:)".into(), 9);
        assert!(can_accept_drop(&fn_sum, &Zone::QueryBlock(0), false));
        assert!(!can_accept_drop(&fn_sum, &Zone::QueryBlock(0), true));
        assert!(!can_accept_drop(&fn_id, &Zone::QueryBlock(0), false));
        assert!(!can_accept_drop(&lib_proj, &Zone::QueryBlock(0), false));
        assert!(!can_accept_drop(&fn_sum, &Zone::Query, false));
        assert!(!can_accept_drop(
            &lib_proj,
            &Zone::SideFuncButton(QueryFunc::Id),
            false
        ));
        assert!(!can_accept_drop(
            &lib_type,
            &Zone::SideFuncButton(QueryFunc::Id),
            false
        ));
        assert!(!can_accept_drop(
            &lib_many_ok,
            &Zone::SideFuncButton(QueryFunc::Id),
            false
        ));
        assert!(!can_accept_drop(
            &many_types,
            &Zone::SideFuncButton(QueryFunc::Id),
            false
        ));
        assert!(can_accept_drop(
            &lib_proj,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(can_accept_drop(
            &lib_type,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(can_accept_drop(
            &lib_many_ok,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(can_accept_drop(
            &many_types,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(!can_accept_drop(
            &items,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(can_accept_drop(&cut_op, &Zone::Trash, false));
        assert!(can_accept_drop(&cut_op, &Zone::Query, false));
    }

    #[test]
    fn drop_helpers_cover_side_filter_stage_and_cut() {
        let proj = parse_tag("project:selector").unwrap();
        let todo = parse_tag("status:todo").unwrap();
        let many = vec![proj.clone(), todo.clone()];

        assert_eq!(
            side_tag_drop_action(
                &Payload::Tag(proj.clone(), Origin::Library),
                true
            ),
            Some(SideTagAction::Attach(vec![proj.clone()]))
        );
        assert_eq!(
            side_tag_drop_action(
                &Payload::Tag(todo.clone(), Origin::Inspector),
                false
            ),
            Some(SideTagAction::Untag(vec![todo.clone()]))
        );
        assert_eq!(
            side_tag_drop_action(
                &Payload::Tags(many.clone(), Origin::Library),
                false
            ),
            Some(SideTagAction::Ignore)
        );
        assert_eq!(
            payload_query_with(&Payload::Tags(many, Origin::Library), |_| None)
                .as_deref(),
            Some("project:selector & status:todo")
        );
        assert_eq!(
            side_filter_drop_target(
                &Payload::Type(TagType::from("status"), Origin::Library),
                &Zone::SideFinder,
            ),
            Some("status:".into())
        );
        assert_eq!(
            staged_payload_id(&Payload::Tag(proj, Origin::Staged(8))),
            Some(8)
        );
        assert_eq!(
            cut_type_payload_id(&Payload::CutOperand("sum(size:)".into(), 12)),
            Some(12)
        );
        assert!(!should_auto_demote_stage_drop(&Zone::Stage));
        assert!(should_auto_demote_stage_drop(&Zone::Query));
        assert!(!should_auto_clear_finder_drop(&Zone::SideFinder));
        assert!(should_auto_clear_finder_drop(&Zone::Query));

        let def_tag = DefDragItem::Tag {
            id: ItemId::Stored(10),
            tag: parse_tag("project:selector").unwrap(),
        };
        let def_type = DefDragItem::Type {
            id: ItemId::Stored(20),
            tag_type: TagType::from("mood"),
        };
        let target_normal = DropItemTarget::Normal(ItemId::Stored(2));
        let target_tag_self = DropItemTarget::TagDef {
            id: ItemId::Stored(10),
            tag: parse_tag("project:selector").unwrap(),
        };
        let target_tag_other = DropItemTarget::TagDef {
            id: ItemId::Stored(11),
            tag: parse_tag("status:todo").unwrap(),
        };
        assert!(can_accept_drop(
            &Payload::DefItems(vec![def_tag.clone()]),
            &Zone::Item(target_normal.clone()),
            false
        ));
        assert!(!can_accept_drop(
            &Payload::DefItems(vec![def_type.clone()]),
            &Zone::Item(target_normal),
            false
        ));
        assert!(!can_accept_drop(
            &Payload::DefItems(vec![def_tag.clone()]),
            &Zone::Item(target_tag_self),
            false
        ));
        assert!(can_accept_drop(
            &Payload::DefItems(vec![def_tag, def_type]),
            &Zone::Item(target_tag_other),
            false
        ));
    }

    #[test]
    fn stage_items_zone_accepts_disjoint_items_and_routes_decal_list() {
        let i1 = ItemId::Stored(1);
        let i2 = ItemId::Stored(2);
        let i3 = ItemId::Stored(3);
        let z_stage = Zone::StageItems {
            stage_id: 42,
            ids: vec![i2, i3],
        };
        assert!(can_accept_drop(&Payload::Items(vec![i1]), &z_stage, false));
        assert!(can_accept_drop(
            &Payload::Items(vec![i1, i2]),
            &z_stage,
            false
        ));
        assert!(can_accept_drop(
            &Payload::StagedItems(99, vec![i1]),
            &z_stage,
            false
        ));
        assert!(!can_accept_drop(
            &Payload::StagedItems(42, vec![i1]),
            &z_stage,
            false
        ));
        assert!(!can_accept_drop(
            &Payload::Items(vec![i2, i3]),
            &z_stage,
            false
        ));
        assert!(!can_accept_drop(&Payload::Items(vec![]), &z_stage, false));
        assert!(should_auto_demote_stage_drop(&z_stage));

        let res = resolve_drop(
            Payload::StagedItems(99, vec![i1, i2]),
            &z_stage,
            QueryFunc::Id,
            |_| None,
        )
        .expect("stage stack-to-stack decal");
        assert_eq!(
            res.action,
            DropAction::DecalItemList {
                from: vec![i1, i2],
                to: vec![i3],
            }
        );
        assert_eq!(res.demote_stage, Some(99));

        let tag = parse_tag("project:selector").unwrap();
        let tag_res = resolve_drop(
            Payload::Tag(tag.clone(), Origin::Library),
            &z_stage,
            QueryFunc::Id,
            |_| None,
        )
        .expect("tag onto stage items");
        assert_eq!(
            tag_res.action,
            DropAction::AttachTags {
                target: AttachTarget::Explicit(vec![i2, i3]),
                tags: vec![tag],
            }
        );
    }
}
