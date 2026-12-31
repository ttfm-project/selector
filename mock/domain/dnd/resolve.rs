use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use super::{
    can_decal_defs, cut_type_payload_id, def_items_editable_tags,
    extract_cut_types, should_auto_clear_finder_drop,
    should_auto_demote_stage_drop, side_filter_drop_target,
    side_tag_drop_action, staged_payload_id, AttachTarget, DefDragItem,
    DropAction, DropItemTarget, DropResolution, Origin, Payload, SideTagAction,
    Zone, UNKNOWN_FAVORITE,
};
use crate::domain::tags::{id_query, is_editable, tag_text};
use crate::query_bar::QueryFunc;
use crate::stage::{tags_query, StageId};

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
                    return Err("同じアイテムへは複写できません");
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
                    return Err("定義アイテムへ複写できません");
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
                    return Err("定義アイテムへ複写できません");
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
        return Err("複写先のアイテムがありません");
    }
    match payload {
        Payload::StagedItems(src_stage, _) if src_stage == stage_id => {
            Err("同じアイテムへは複写できません")
        }
        Payload::Items(from) | Payload::StagedItems(_, from) => {
            let to: Vec<ItemId> =
                ids.into_iter().filter(|id| !from.contains(id)).collect();
            if from.is_empty() || to.is_empty() {
                return Err("同じアイテムへは複写できません");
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
        Zone::QueryInsert(index) => match resolve_query_drop(payload)? {
            DropAction::AppendQueryOperands {
                operands,
                consume_func,
            } => DropAction::InsertQueryOperands {
                index: *index,
                operands,
                consume_func,
            },
            DropAction::AppendQueryIds(ids) => {
                DropAction::InsertQueryIds { index: *index, ids }
            }
            other => other,
        },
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
        Zone::SideAt {
            ordered_types,
            insert_before,
        } => match resolve_side_drop(payload, false)? {
            DropAction::RemoveInspectorTags(tags) => {
                DropAction::UntagAndReorderType {
                    tags,
                    ordered_types: ordered_types.clone(),
                    insert_before: *insert_before,
                }
            }
            other => other,
        },
        Zone::SideTagAt {
            ordered_tags,
            insert_before,
        } => match resolve_side_drop(payload, false)? {
            DropAction::RemoveInspectorTags(tags) => {
                DropAction::UntagAndReorderTag {
                    tags,
                    ordered_tags: ordered_tags.clone(),
                    insert_before: *insert_before,
                }
            }
            other => other,
        },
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
