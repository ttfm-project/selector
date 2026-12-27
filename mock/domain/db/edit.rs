use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::{bail, Result};
use ttfm::config::ConfirmMode;
use ttfm::edit::confirm::ConfirmPrompt;
use ttfm::edit::{DataInput, EditOp, EditResponse, QueryType, WriteOptions};
use ttfm::indexing::Indexer;
use ttfm::types::ItemId;
use ttfm::{ItemKind, TagType, TypedTag};

use super::tag_sources::is_custom;
use super::{edit_op, Db};
use crate::domain::rank_adjust::{CREATED_ITEM_RANK, CREATED_TYPE_RANK};
use crate::domain::tags::{
    can_delete_library_tag, can_delete_library_type, escape_ttql_quoted,
    id_query, tag_exact_query, tag_exact_search_query, tag_glob_query,
    type_definition_query,
};

/// Counts of stored items and definitions affected by a library delete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeleteSummary {
    pub affected_items: usize,
    pub stored_tag_defs: usize,
    pub stored_type_defs: usize,
}

impl DeleteSummary {
    pub fn is_empty(&self) -> bool {
        self.affected_items == 0
            && self.stored_tag_defs == 0
            && self.stored_type_defs == 0
    }
}

/// Outcome counts reported after deleting Tags or Types from the Library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeleteResult {
    pub untagged_items: usize,
    pub deleted_defs: usize,
}

fn dedup_tags(tags: &[TypedTag]) -> Result<Vec<TypedTag>> {
    if tags.is_empty() {
        bail!("削除対象のタグが指定されていません");
    }
    let mut out = Vec::new();
    for tag in tags {
        if !can_delete_library_tag(tag) {
            bail!("削除できないタグが含まれています: {tag}");
        }
        if !out.contains(tag) {
            out.push(tag.clone());
        }
    }
    Ok(out)
}

fn dedup_types(types: &[TagType]) -> Result<Vec<TagType>> {
    if types.is_empty() {
        bail!("削除対象の Type が指定されていません");
    }
    let mut out = Vec::new();
    for tag_type in types {
        if !can_delete_library_type(tag_type) {
            bail!("削除できない Type が含まれています: {tag_type}");
        }
        if !out.contains(tag_type) {
            out.push(tag_type.clone());
        }
    }
    Ok(out)
}

impl Db {
    pub(crate) fn edit_noconfirm(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
    ) -> Result<EditResponse> {
        self.assert_writable();
        self.invalidate_cache();
        let op = edit_op(search, edit, query_type)?;
        let res = ttfm::edit::edit_with_io(
            &self.store,
            &self.registry,
            op,
            WriteOptions::noconfirm(),
            &mut Vec::new(),
            &mut std::io::empty(),
            &mut std::io::sink(),
        )?;
        self.invalidate_cache();
        self.refresh_type_configs();
        Ok(res)
    }

    pub(super) fn seed(&self, search: &str, tag: &str) -> Result<EditResponse> {
        self.edit_noconfirm(search, Some(tag), QueryType::Tag)
    }

    pub fn edit(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.edit_with_options(
            search,
            edit,
            query_type,
            WriteOptions::interactive().on_confirm(ConfirmMode::Always),
            prompt,
        )
    }

    fn invalidate_if_changed(&self, res: &EditResponse) {
        if res.updated + res.fs_ops + res.deleted + res.new_items > 0 {
            self.invalidate_cache();
        }
    }

    pub fn edit_with_options(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.assert_writable();
        let op = edit_op(search, edit, query_type)?;
        let res = match ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            op,
            options,
            &mut Vec::new(),
            prompt,
        ) {
            Ok(res) => res,
            Err(err) => {
                self.invalidate_cache();
                return Err(err);
            }
        };
        self.invalidate_if_changed(&res);
        self.refresh_type_configs();
        Ok(res)
    }

    pub fn edit_with_data_input(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
        input: &mut dyn DataInput,
    ) -> Result<EditResponse> {
        self.assert_writable();
        let op = edit_op(search, edit, query_type)?;
        let res = match ttfm::edit::edit_with_input(
            &self.store,
            &self.registry,
            op,
            options,
            &mut Vec::new(),
            prompt,
            input,
        ) {
            Ok(res) => res,
            Err(err) => {
                self.invalidate_cache();
                return Err(err);
            }
        };
        self.invalidate_if_changed(&res);
        self.refresh_type_configs();
        Ok(res)
    }

    pub fn replace(
        &self,
        old: &str,
        new: &str,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.assert_writable();
        let res = match ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            EditOp::Replace { old, new },
            WriteOptions::interactive().on_confirm(ConfirmMode::Always),
            &mut Vec::new(),
            prompt,
        ) {
            Ok(res) => res,
            Err(err) => {
                self.invalidate_cache();
                return Err(err);
            }
        };
        self.invalidate_if_changed(&res);
        self.refresh_type_configs();
        Ok(res)
    }

    pub fn decal_with_options(
        &self,
        from: &str,
        type_query: &str,
        to: &str,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.assert_writable();
        let res = match ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            EditOp::Decal {
                from,
                type_query,
                to,
            },
            options,
            &mut Vec::new(),
            prompt,
        ) {
            Ok(res) => res,
            Err(err) => {
                self.invalidate_cache();
                return Err(err);
            }
        };
        self.invalidate_if_changed(&res);
        self.refresh_type_configs();
        Ok(res)
    }

    pub fn create_type(&self, tag_type: &TagType) -> Result<bool> {
        self.assert_writable();
        if self.knows_type(tag_type) {
            return Ok(false);
        }
        self.invalidate_cache();
        let name = tag_type.to_string();
        let id = ttfm::add_item(&self.store, &self.registry, "type", &name)?;
        ttfm::rank::set_rank_by_id(
            &self.store,
            &self.registry,
            id,
            ItemKind::Type,
            CREATED_TYPE_RANK,
        )?;
        self.refresh_type_configs();
        Ok(true)
    }

    pub(super) fn promote_seeded_custom_ranks(&self) -> Result<()> {
        for item in self.short_hits("type:*", None) {
            let key = crate::domain::tags::definition_key(&item);
            if !super::tag_sources::is_custom_name(&key) {
                continue;
            }
            if item.id.is_stored() {
                if item.rank < CREATED_TYPE_RANK {
                    ttfm::rank::set_rank_by_id(
                        &self.store,
                        &self.registry,
                        item.id.as_i64(),
                        ItemKind::Type,
                        CREATED_TYPE_RANK,
                    )?;
                }
            } else {
                let id =
                    ttfm::add_item(&self.store, &self.registry, "type", &key)?;
                ttfm::rank::set_rank_by_id(
                    &self.store,
                    &self.registry,
                    id,
                    ItemKind::Type,
                    CREATED_TYPE_RANK,
                )?;
            }
        }
        self.refresh_type_configs();
        self.invalidate_cache();
        Ok(())
    }

    pub fn create_tag(&self, tag: &TypedTag) -> Result<bool> {
        self.assert_writable();
        if self.is_defined(tag) {
            return Ok(false);
        }
        self.invalidate_cache();
        let content = tag.to_string();
        let id = ttfm::add_item(&self.store, &self.registry, "tag", &content)?;
        ttfm::rank::set_rank_by_id(
            &self.store,
            &self.registry,
            id,
            ItemKind::Tag,
            CREATED_ITEM_RANK,
        )?;
        if is_custom(&tag.tag_type()) {
            if let Some(ty_item) = self.find_type_item(&tag.tag_type()) {
                if ty_item.rank < CREATED_TYPE_RANK && ty_item.id.is_stored() {
                    ttfm::rank::set_rank_by_id(
                        &self.store,
                        &self.registry,
                        ty_item.id.as_i64(),
                        ItemKind::Type,
                        CREATED_TYPE_RANK,
                    )?;
                }
            }
        }
        Ok(true)
    }

    /// Count stored items and tag definitions affected by deleting `tags`.
    pub fn plan_delete_tags(&self, tags: &[TypedTag]) -> Result<DeleteSummary> {
        let unique = dedup_tags(tags)?;
        let mut item_ids = HashSet::new();
        let mut stored_tag_defs = 0;
        for tag in &unique {
            let search_q = tag_exact_search_query(tag);
            for item in self.items(&search_q)? {
                if item.id.is_stored() {
                    item_ids.insert(item.id);
                }
            }
            if self
                .find_tag_item(tag)
                .is_some_and(|item| item.id.is_stored())
            {
                stored_tag_defs += 1;
            }
        }
        Ok(DeleteSummary {
            affected_items: item_ids.len(),
            stored_tag_defs,
            stored_type_defs: 0,
        })
    }

    /// Untag `tags` from all matching items and delete stored tag definitions.
    pub fn delete_library_tags(
        &self,
        tags: &[TypedTag],
    ) -> Result<DeleteResult> {
        self.assert_writable();
        let unique = dedup_tags(tags)?;
        let mut out = DeleteResult::default();
        for tag in &unique {
            let search_q = tag_exact_search_query(tag);
            if !self.items(&search_q)?.is_empty() {
                let res = self.edit_noconfirm(
                    &search_q,
                    Some(&search_q),
                    QueryType::Untag,
                )?;
                out.untagged_items += res.updated + res.deleted;
            }
            if self
                .find_tag_item(tag)
                .is_some_and(|item| item.id.is_stored())
            {
                let def_q = tag_exact_query(tag);
                let res = self.edit_noconfirm(
                    &def_q,
                    Some("item_id:"),
                    QueryType::Untag,
                )?;
                out.deleted_defs += res.deleted;
            }
        }
        Ok(out)
    }

    /// Count items, tag defs, and type defs affected by deleting `types`.
    pub fn plan_delete_types(
        &self,
        types: &[TagType],
    ) -> Result<DeleteSummary> {
        let unique = dedup_types(types)?;
        for tag_type in &unique {
            if !can_delete_library_type(tag_type) {
                bail!("この Type は削除できません: {tag_type}");
            }
        }
        let mut item_ids = HashSet::new();
        let mut stored_tag_defs = 0;
        let mut stored_type_defs = 0;
        for tag_type in &unique {
            let name = tag_type.to_string();
            for item in self.items(&format!("{name}:*"))? {
                if item.id.is_stored() {
                    item_ids.insert(item.id);
                }
            }
            for item in self.items(&tag_glob_query(&name, ""))? {
                if item.item_kind == ItemKind::Tag && item.id.is_stored() {
                    stored_tag_defs += 1;
                }
            }
            if self
                .find_type_item(tag_type)
                .is_some_and(|item| item.id.is_stored())
            {
                stored_type_defs += 1;
            }
        }
        Ok(DeleteSummary {
            affected_items: item_ids.len(),
            stored_tag_defs,
            stored_type_defs,
        })
    }

    /// Untag `types` from all items and remove stored tag & type definitions.
    pub fn delete_library_types(
        &self,
        types: &[TagType],
    ) -> Result<DeleteResult> {
        self.assert_writable();
        let unique = dedup_types(types)?;
        for tag_type in &unique {
            if !can_delete_library_type(tag_type) {
                bail!("この Type は削除できません: {tag_type}");
            }
        }
        let mut out = DeleteResult::default();
        for tag_type in &unique {
            let name = tag_type.to_string();
            let attached_q = format!("{name}:*");
            if !self.items(&attached_q)?.is_empty() {
                let res = self.edit_noconfirm(
                    &attached_q,
                    Some(&format!("{name}:")),
                    QueryType::Untag,
                )?;
                out.untagged_items += res.updated + res.deleted;
            }
            let tag_defs_q = tag_glob_query(&name, "");
            let has_tag_defs = self
                .items(&tag_defs_q)?
                .iter()
                .any(|i| i.item_kind == ItemKind::Tag && i.id.is_stored());
            if has_tag_defs {
                let res = self.edit_noconfirm(
                    &tag_defs_q,
                    Some("item_id:"),
                    QueryType::Untag,
                )?;
                out.deleted_defs += res.deleted;
            }
            if self
                .find_type_item(tag_type)
                .is_some_and(|item| item.id.is_stored())
            {
                let def_q = type_definition_query(tag_type);
                let res = self.edit_noconfirm(
                    &def_q,
                    Some("item_id:"),
                    QueryType::Untag,
                )?;
                out.deleted_defs += res.deleted;
            }
        }
        Ok(out)
    }

    /// Untag `tags` from selected `ids` while preserving library definitions.
    pub fn untag_items_tags(
        &self,
        ids: &[ItemId],
        tags: &[TypedTag],
    ) -> Result<usize> {
        self.assert_writable();
        let unique = dedup_tags(tags)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let search = id_query(ids);
        let edit = unique
            .iter()
            .map(tag_exact_search_query)
            .collect::<Vec<_>>()
            .join(" ");
        let res =
            self.edit_noconfirm(&search, Some(&edit), QueryType::Untag)?;
        Ok(res.updated + res.deleted)
    }

    /// Untag all tags of `types` from selected `ids` while keeping defs.
    pub fn untag_items_types(
        &self,
        ids: &[ItemId],
        types: &[TagType],
    ) -> Result<usize> {
        self.assert_writable();
        let unique = dedup_types(types)?;
        for tag_type in &unique {
            if !can_delete_library_type(tag_type) {
                bail!("この Type は削除できません: {tag_type}");
            }
        }
        if ids.is_empty() {
            return Ok(0);
        }
        let search = id_query(ids);
        let edit = unique
            .iter()
            .map(|ty| format!("{ty}:"))
            .collect::<Vec<_>>()
            .join(" ");
        let res =
            self.edit_noconfirm(&search, Some(&edit), QueryType::Untag)?;
        Ok(res.updated + res.deleted)
    }

    pub fn register(&self, paths: &[PathBuf]) -> Result<Vec<ItemId>> {
        self.assert_writable();
        self.invalidate_cache();
        Indexer::new(&self.store, &self.registry).run(paths, None, false)?;
        self.ids_of(paths)
    }

    pub fn ids_of(&self, paths: &[PathBuf]) -> Result<Vec<ItemId>> {
        let mut ids = Vec::new();
        for path in paths {
            let escaped = escape_ttql_quoted(&path.to_string_lossy(), true);
            let query = format!("path:\"{escaped}\"");
            ids.extend(self.items(&query)?.first().map(|item| item.id));
        }
        Ok(ids)
    }
}
