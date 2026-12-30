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
use crate::domain::rank_adjust::{
    CREATED_ITEM_RANK, CREATED_TYPE_RANK, TAG_RANK_BOOST, TAG_RANK_UPDATED_AT,
};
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
    pub fn has_rank_boost_replace_strategy(&self) -> bool {
        let is_replace = |name: &str| {
            self.registry
                .type_config(&TagType::from(name))
                .and_then(|cfg| cfg.strategy)
                == Some(ttfm::edit::EditStrategy::Replace)
        };
        is_replace(TAG_RANK_BOOST) && is_replace(TAG_RANK_UPDATED_AT)
    }

    /// Ensure `selector_rank_boost` and `selector_rank_updated_at` use
    /// `strategy:replace` so subsequent rank boosts need no `Untag` step.
    pub fn ensure_rank_boost_replace_strategy(&self) -> Result<bool> {
        if self.has_rank_boost_replace_strategy() {
            return Ok(false);
        }
        self.assert_writable();
        ttfm::get_or_create_item(
            &self.store,
            &self.registry,
            "type",
            TAG_RANK_BOOST,
        )?;
        ttfm::get_or_create_item(
            &self.store,
            &self.registry,
            "type",
            TAG_RANK_UPDATED_AT,
        )?;
        let search =
            format!("type:{TAG_RANK_BOOST} | type:{TAG_RANK_UPDATED_AT}");
        self.edit_noconfirm(
            &search,
            Some("strategy:replace rank:0"),
            QueryType::Tag,
        )?;
        Ok(true)
    }

    pub(crate) fn edit_noconfirm(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
    ) -> Result<EditResponse> {
        self.edit_noconfirm_scoped(search, edit, query_type, false)
    }

    pub(crate) fn edit_noconfirm_scoped(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        preserve_library: bool,
    ) -> Result<EditResponse> {
        self.assert_writable();
        let op = edit_op(search, edit, query_type)?;
        self.count_write_query();
        let res = ttfm::edit::edit_with_io(
            &self.store,
            &self.registry,
            op,
            WriteOptions::noconfirm(),
            &mut Vec::new(),
            &mut std::io::empty(),
            &mut std::io::sink(),
        )?;
        self.invalidate_after_edit(&res, preserve_library);
        Ok(res)
    }

    pub(super) fn seed(&self, search: &str, tag: &str) -> Result<EditResponse> {
        self.edit_noconfirm(search, Some(tag), QueryType::Tag)
    }

    #[cfg(test)]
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

    fn invalidate_after_edit(
        &self,
        res: &EditResponse,
        preserve_library: bool,
    ) {
        if res.updated + res.fs_ops + res.deleted + res.new_items == 0 {
            return;
        }
        if preserve_library && res.new_items == 0 {
            self.invalidate_items_cache();
        } else {
            self.invalidate_cache();
        }
    }

    fn invalidate_if_changed(&self, res: &EditResponse) {
        self.invalidate_after_edit(res, false);
    }

    pub fn edit_with_options(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.edit_with_options_scoped(
            search, edit, query_type, options, prompt, false,
        )
    }

    pub(crate) fn edit_with_options_scoped(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
        preserve_library: bool,
    ) -> Result<EditResponse> {
        self.assert_writable();
        let op = edit_op(search, edit, query_type)?;
        self.count_write_query();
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
        self.invalidate_after_edit(&res, preserve_library);
        Ok(res)
    }

    #[cfg(test)]
    pub fn edit_with_data_input(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
        input: &mut dyn DataInput,
    ) -> Result<EditResponse> {
        self.edit_with_data_input_scoped(
            search, edit, query_type, options, prompt, input, false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn edit_with_data_input_scoped(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
        input: &mut dyn DataInput,
        preserve_library: bool,
    ) -> Result<EditResponse> {
        self.assert_writable();
        let op = edit_op(search, edit, query_type)?;
        self.count_write_query();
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
        self.invalidate_after_edit(&res, preserve_library);
        Ok(res)
    }

    pub fn replace(
        &self,
        old: &str,
        new: &str,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.replace_with_options(
            old,
            new,
            WriteOptions::interactive().on_confirm(ConfirmMode::Always),
            prompt,
        )
    }

    pub fn replace_with_options(
        &self,
        old: &str,
        new: &str,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.assert_writable();
        self.count_write_query();
        let res = match ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            EditOp::Replace { old, new },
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
        self.count_write_query();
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
        Ok(res)
    }

    pub fn create_type(&self, tag_type: &TagType) -> Result<bool> {
        self.create_type_inner(tag_type, true)
    }

    pub(crate) fn create_type_deferred_rank(
        &self,
        tag_type: &TagType,
    ) -> Result<bool> {
        self.create_type_inner(tag_type, false)
    }

    fn create_type_inner(
        &self,
        tag_type: &TagType,
        set_rank: bool,
    ) -> Result<bool> {
        self.assert_writable();
        if self.knows_type(tag_type) {
            return Ok(false);
        }
        let name = tag_type.to_string();
        self.count_write_query();
        let id = ttfm::add_item(&self.store, &self.registry, "type", &name)?;
        self.invalidate_cache();
        if set_rank {
            self.count_write_query();
            ttfm::rank::set_rank_by_id(
                &self.store,
                &self.registry,
                id,
                ItemKind::Type,
                CREATED_TYPE_RANK,
            )?;
        }
        Ok(true)
    }

    /// Persist `type_rank` values for custom or built-in Types in DuckDB.
    pub fn set_type_ranks(&self, updates: &[(TagType, i64)]) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        self.assert_writable();
        for (tag_type, new_rank) in updates {
            let id = ttfm::get_or_create_item(
                &self.store,
                &self.registry,
                "type",
                &tag_type.to_string(),
            )?;
            self.count_write_query();
            ttfm::rank::set_rank_by_id(
                &self.store,
                &self.registry,
                id,
                ItemKind::Type,
                *new_rank,
            )?;
        }
        self.invalidate_items_cache();
        self.type_items.borrow_mut().take();
        if let Some(map) = self.type_ranks.borrow_mut().as_mut() {
            for (tag_type, new_rank) in updates {
                map.insert(tag_type.to_string(), *new_rank);
            }
        }
        let missing_name =
            self.type_names.borrow().as_ref().is_some_and(|names| {
                updates
                    .iter()
                    .any(|(ty, _)| !names.iter().any(|n| n == ty.as_str()))
            });
        if missing_name {
            self.type_names.borrow_mut().take();
            self.tag_cache.borrow_mut().clear();
            self.cross_dict_cache.borrow_mut().clear();
        }
        Ok(())
    }

    /// Persist `tag_rank` values for Tag definitions in DuckDB.
    pub fn set_tag_ranks(&self, updates: &[(TypedTag, i64)]) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        self.assert_writable();
        for (tag, new_rank) in updates {
            let id = ttfm::get_or_create_item(
                &self.store,
                &self.registry,
                "tag",
                &tag.to_string(),
            )?;
            self.count_write_query();
            ttfm::rank::set_rank_by_id(
                &self.store,
                &self.registry,
                id,
                ItemKind::Tag,
                *new_rank,
            )?;
        }
        self.invalidate_items_cache();
        let mut created_any = false;
        if let Some(map) = self.tag_ranks.borrow_mut().as_mut() {
            for (tag, new_rank) in updates {
                let text_key = crate::domain::tags::tag_text(tag);
                if !map.get(&text_key).is_some_and(|(_, stored)| *stored) {
                    created_any = true;
                }
                map.insert(text_key, (*new_rank, true));
                map.insert(tag.to_string(), (*new_rank, true));
            }
        }
        self.tag_cache.borrow_mut().clear();
        if created_any {
            self.tag_partitions.borrow_mut().take();
            self.cross_dict_cache.borrow_mut().clear();
        }
        Ok(())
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
        self.create_tag_inner(tag, true)
    }

    pub(crate) fn create_tag_deferred_rank(
        &self,
        tag: &TypedTag,
    ) -> Result<bool> {
        self.create_tag_inner(tag, false)
    }

    fn create_tag_inner(&self, tag: &TypedTag, set_rank: bool) -> Result<bool> {
        self.assert_writable();
        if self.is_defined(tag) {
            return Ok(false);
        }
        let type_promote_id = if is_custom(&tag.tag_type())
            && self.type_rank(&tag.tag_type()) < CREATED_TYPE_RANK
        {
            self.find_type_item(&tag.tag_type())
                .filter(|ty| ty.rank < CREATED_TYPE_RANK && ty.id.is_stored())
                .map(|ty| ty.id.as_i64())
        } else {
            None
        };
        let content = tag.to_string();
        self.count_write_query();
        let id = ttfm::add_item(&self.store, &self.registry, "tag", &content)?;
        self.invalidate_cache();
        if set_rank {
            self.count_write_query();
            ttfm::rank::set_rank_by_id(
                &self.store,
                &self.registry,
                id,
                ItemKind::Tag,
                CREATED_ITEM_RANK,
            )?;
        }
        if let Some(ty_id) = type_promote_id {
            self.count_write_query();
            ttfm::rank::set_rank_by_id(
                &self.store,
                &self.registry,
                ty_id,
                ItemKind::Type,
                CREATED_TYPE_RANK,
            )?;
        }
        Ok(true)
    }

    fn stored_tag_defs_matching(&self, unique: &[TypedTag]) -> Vec<TypedTag> {
        let mut by_key: std::collections::HashMap<String, &TypedTag> =
            std::collections::HashMap::new();
        let mut queries = Vec::new();
        for tag in unique {
            let kind = tag.tag_type().to_string();
            let origins = self.partition_origins(&kind);
            if origins == 0 {
                continue;
            }
            let exact = tag.to_string();
            by_key.insert(exact.clone(), tag);
            let has_glob = exact.contains(['*', '?', '[']);
            if origins == 1 && !has_glob {
                queries.push(tag_exact_query(tag));
            } else {
                queries.push(tag_glob_query(&kind, &tag.label.as_str()));
            }
        }
        if queries.is_empty() {
            return Vec::new();
        }
        let mut found_keys = HashSet::new();
        for chunk in queries.chunks(super::ID_QUERY_CHUNK) {
            let query = chunk.join(" | ");
            let Ok(items) = self.items(&query) else {
                continue;
            };
            for item in items {
                if item.item_kind == ItemKind::Tag && item.id.is_stored() {
                    let key = crate::domain::tags::definition_key(&item);
                    if by_key.contains_key(&key) {
                        found_keys.insert(key);
                    }
                }
            }
        }
        unique
            .iter()
            .filter(|t| found_keys.contains(&t.to_string()))
            .cloned()
            .collect()
    }

    /// Count stored items and tag definitions affected by deleting `tags`.
    pub fn plan_delete_tags(&self, tags: &[TypedTag]) -> Result<DeleteSummary> {
        let unique = dedup_tags(tags)?;
        let mut item_ids = HashSet::new();
        for chunk in unique.chunks(super::ID_QUERY_CHUNK) {
            let search_q = chunk
                .iter()
                .map(tag_exact_search_query)
                .collect::<Vec<_>>()
                .join(" | ");
            for item in self.items(&search_q)? {
                if item.id.is_stored() {
                    item_ids.insert(item.id);
                }
            }
        }
        let stored_tag_defs = self.stored_tag_defs_matching(&unique).len();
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
        for chunk in unique.chunks(super::ID_QUERY_CHUNK) {
            let search_q = chunk
                .iter()
                .map(tag_exact_search_query)
                .collect::<Vec<_>>()
                .join(" | ");
            let untag_q = chunk
                .iter()
                .map(tag_exact_search_query)
                .collect::<Vec<_>>()
                .join(" ");
            let res = self.edit_noconfirm(
                &search_q,
                Some(&untag_q),
                QueryType::Untag,
            )?;
            out.untagged_items += res.updated + res.deleted;
        }
        let stored_defs = self.stored_tag_defs_matching(&unique);
        for chunk in stored_defs.chunks(super::ID_QUERY_CHUNK) {
            let def_q = chunk
                .iter()
                .map(tag_exact_query)
                .collect::<Vec<_>>()
                .join(" | ");
            let res = self.edit_noconfirm(
                &def_q,
                Some("item_id:"),
                QueryType::Untag,
            )?;
            out.deleted_defs += res.deleted;
        }
        Ok(out)
    }

    /// Count items, tag defs, and type defs affected by deleting `types`.
    pub fn plan_delete_types(
        &self,
        types: &[TagType],
    ) -> Result<DeleteSummary> {
        let unique = dedup_types(types)?;
        let mut item_ids = HashSet::new();
        let mut stored_tag_defs = 0;
        let mut stored_type_defs = 0;
        for chunk in unique.chunks(super::ID_QUERY_CHUNK) {
            let attached_q = chunk
                .iter()
                .map(|ty| format!("{ty}:*"))
                .collect::<Vec<_>>()
                .join(" | ");
            for item in self.items(&attached_q)? {
                if item.id.is_stored() {
                    item_ids.insert(item.id);
                }
            }
            let tag_defs_q = chunk
                .iter()
                .map(|ty| tag_glob_query(&ty.to_string(), ""))
                .collect::<Vec<_>>()
                .join(" | ");
            for item in self.items(&tag_defs_q)? {
                if item.item_kind == ItemKind::Tag && item.id.is_stored() {
                    stored_tag_defs += 1;
                }
            }
        }
        for tag_type in &unique {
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
        let mut out = DeleteResult::default();
        for chunk in unique.chunks(super::ID_QUERY_CHUNK) {
            let attached_q = chunk
                .iter()
                .map(|ty| format!("{ty}:*"))
                .collect::<Vec<_>>()
                .join(" | ");
            let untag_q = chunk
                .iter()
                .map(|ty| format!("{ty}:"))
                .collect::<Vec<_>>()
                .join(" ");
            let res = self.edit_noconfirm(
                &attached_q,
                Some(&untag_q),
                QueryType::Untag,
            )?;
            out.untagged_items += res.updated + res.deleted;
        }
        for chunk in unique.chunks(super::ID_QUERY_CHUNK) {
            let tag_defs_q = chunk
                .iter()
                .map(|ty| tag_glob_query(&ty.to_string(), ""))
                .collect::<Vec<_>>()
                .join(" | ");
            let res = self.edit_noconfirm(
                &tag_defs_q,
                Some("item_id:"),
                QueryType::Untag,
            )?;
            out.deleted_defs += res.deleted;
        }
        let stored_type_queries: Vec<String> = unique
            .iter()
            .filter(|ty| {
                self.find_type_item(ty)
                    .is_some_and(|item| item.id.is_stored())
            })
            .map(type_definition_query)
            .collect();
        for chunk in stored_type_queries.chunks(super::ID_QUERY_CHUNK) {
            let def_q = chunk.join(" | ");
            let res = self.edit_noconfirm(
                &def_q,
                Some("item_id:"),
                QueryType::Untag,
            )?;
            out.deleted_defs += res.deleted;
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

    pub(crate) fn ids_map_of(
        &self,
        paths: &[PathBuf],
    ) -> Result<std::collections::HashMap<PathBuf, ItemId>> {
        if paths.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let mut by_str: std::collections::HashMap<String, ItemId> =
            std::collections::HashMap::new();
        for chunk in paths.chunks(super::ID_QUERY_CHUNK) {
            let query = chunk
                .iter()
                .map(|path| {
                    let escaped =
                        escape_ttql_quoted(&path.to_string_lossy(), true);
                    format!("path:\"{escaped}\"")
                })
                .collect::<Vec<_>>()
                .join(" | ");
            for item in self.items(&query)? {
                for entry in &item.tags.entries {
                    let tag = &entry.typed_tag;
                    if tag.tag_type() == TagType::Base(ttfm::types::SType::Path)
                    {
                        by_str.entry(tag.label.as_str()).or_insert(item.id);
                    }
                }
                if let Some(p) = crate::domain::tags::item_path(&item) {
                    by_str
                        .entry(p.to_string_lossy().into_owned())
                        .or_insert(item.id);
                }
            }
        }
        let mut out = std::collections::HashMap::with_capacity(paths.len());
        for path in paths {
            if let Some(id) = by_str.get(path.to_string_lossy().as_ref()) {
                out.insert(path.clone(), *id);
            }
        }
        Ok(out)
    }

    pub fn ids_of(&self, paths: &[PathBuf]) -> Result<Vec<ItemId>> {
        let map = self.ids_map_of(paths)?;
        let mut ids = Vec::with_capacity(paths.len());
        for path in paths {
            if let Some(id) = map.get(path) {
                ids.push(*id);
            }
        }
        Ok(ids)
    }
}
