use std::rc::Rc;

use ttfm::{ItemKind, TagType};

use super::samples::SharedSampleSlot;
use super::Db;
use crate::domain::tags::parse_tag;

#[test]
fn shared_samples_tls_slot_has_no_destructor() {
    assert!(!std::mem::needs_drop::<SharedSampleSlot>());
}

#[test]
#[should_panic(expected = "Db::shared_samples()")]
fn shared_samples_panics_on_mutation() {
    let db = Db::shared_samples();
    let _ = db.create_type(&TagType::from("forbidden_shared"));
}

#[test]
fn with_samples_isolates_copies_and_shared_samples_reuses_instance() {
    let a = Db::with_samples().unwrap();
    let b = Db::with_samples().unwrap();
    let seeded = parse_tag("project:selector").unwrap();
    assert!(a.knows_tag(&seeded));
    assert!(b.knows_tag(&seeded));

    let iso_mood = TagType::from("iso_mood");
    let iso_tag = parse_tag("project:iso_only").unwrap();
    assert!(a.create_type(&iso_mood).unwrap());
    assert!(a.create_tag(&iso_tag).unwrap());
    assert!(a.knows_type(&iso_mood));
    assert!(a.knows_tag(&iso_tag));
    assert!(!b.knows_type(&iso_mood));
    assert!(!b.knows_tag(&iso_tag));

    let s1 = Db::shared_samples();
    let s2 = Db::shared_samples();
    assert!(Rc::ptr_eq(&s1, &s2));
    assert!(s1.knows_tag(&seeded));
}

#[test]
fn find_tag_item_and_find_type_item_return_full_items() {
    let db = Db::with_samples().unwrap();
    let proj = parse_tag("project:selector").unwrap();
    assert!(db.find_tag_item(&proj).is_none());

    let beta = parse_tag("project:beta").unwrap();
    assert!(db.create_tag(&beta).unwrap());
    let found = db.find_tag_item(&beta).unwrap();
    assert_eq!(found.item_kind, ItemKind::Tag);
    assert!(found.id.is_stored());
    assert_eq!(db.tag_rank(&beta), Some(found.rank));

    let missing = parse_tag("project:does_not_exist").unwrap();
    assert!(db.find_tag_item(&missing).is_none());
    assert!(db.tag_rank(&missing).is_none());

    let mood = TagType::from("mood");
    assert!(db.find_type_item(&mood).is_none());
    assert!(db.create_type(&mood).unwrap());
    let found_type = db.find_type_item(&mood).unwrap();
    assert_eq!(found_type.item_kind, ItemKind::Type);
    assert!(found_type.id.is_stored());
}

#[test]
fn partition_type_name_decodes_plain_and_hive_escaped_names() {
    use super::partition_type_name;
    use crate::test_support::TempHome;

    let dir = TempHome::new("partition-type-name");
    let plain = dir.join("type=project");
    let escaped = dir.join("type=%E6%97%A5%E6%9C%AC");
    let empty = dir.join("type=empty");
    let other = dir.join("other");

    for p in [&plain, &escaped, &empty, &other] {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(plain.join("a.parquet"), b"").unwrap();
    std::fs::write(escaped.join("a.parquet"), b"").unwrap();
    std::fs::write(other.join("a.parquet"), b"").unwrap();

    assert_eq!(partition_type_name(&plain), Some("project".to_string()));
    assert_eq!(partition_type_name(&escaped), Some("日本".to_string()));
    assert_eq!(partition_type_name(&empty), None);
    assert_eq!(partition_type_name(&other), None);
}

#[test]
fn indexed_dirs_and_is_dir_indexed_reflect_sample_db_and_external_dir() {
    use crate::test_support::TempHome;

    let db = Db::with_samples().unwrap();
    let dirs = db.indexed_dirs();
    let photos = dirs
        .iter()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("photos"))
        .expect("sample photos dir should be indexed");
    assert!(db.is_dir_indexed(photos));
    assert!(db.is_dir_indexed(&photos.join("not_created_yet")));

    let outside = TempHome::new("db-outside-index");
    assert!(!db.is_dir_indexed(&outside));
}

mod streams {
    use std::collections::VecDeque;

    use super::super::tag_query::{
        active_window_len, advance_stream_after_pop,
        partition_broad_match_tags, seeded_shuffle, SourceStream, TagFilter,
        RANDOM_MIX_WINDOW,
    };
    use super::super::tag_sources::{SourceMatch, TagSource};
    use crate::domain::tags::parse_tag;

    fn test_stream(
        label: &str,
        buffered: usize,
        exhausted: bool,
    ) -> SourceStream {
        let queue = (0..buffered)
            .map(|i| parse_tag(&format!("{label}:v{i}")).unwrap())
            .collect::<VecDeque<_>>();
        SourceStream {
            source: TagSource::Dictionary {
                query: label.to_string(),
                mode: SourceMatch::All,
            },
            offset: 0,
            exhausted,
            buffered: queue,
        }
    }

    fn stream_name(s: &SourceStream) -> &str {
        s.source.query().unwrap_or("")
    }

    #[test]
    fn active_window_len_caps_random_streams_and_keeps_linear_one() {
        assert_eq!(active_window_len(0, true), 0);
        assert_eq!(active_window_len(2, true), 2);
        assert_eq!(active_window_len(10, true), RANDOM_MIX_WINDOW);
        assert_eq!(active_window_len(0, false), 0);
        assert_eq!(active_window_len(10, false), 1);
    }

    #[test]
    fn advance_stream_after_pop_rotates_and_removes_appropriately() {
        let mut streams = vec![
            test_stream("s0", 1, false),
            test_stream("s1", 0, false),
            test_stream("s2", 0, true),
            test_stream("s3", 2, false),
            test_stream("s4", 2, false),
            test_stream("s5", 2, false),
        ];
        let mut rr = 0;
        advance_stream_after_pop(&mut streams, 0, &mut rr, true);
        assert_eq!(rr, 1);
        assert_eq!(stream_name(&streams[0]), "s0");

        advance_stream_after_pop(&mut streams, 1, &mut rr, true);
        assert_eq!(rr, 1);
        assert_eq!(stream_name(&streams.last().unwrap()), "s1");

        advance_stream_after_pop(&mut streams, 1, &mut rr, true);
        assert_eq!(streams.len(), 5);
        assert_eq!(rr, 1);
        assert!(!streams.iter().any(|s| stream_name(s) == "s2"));

        advance_stream_after_pop(&mut streams, 1, &mut rr, false);
        assert_eq!(streams.len(), 5);
        assert_eq!(rr, 1);
    }

    #[test]
    fn partition_broad_match_tags_shuffles_extra_attrs_equally_when_random() {
        let loaded = vec![
            parse_tag("item_id:1").unwrap(),
            parse_tag("rank:0").unwrap(),
            parse_tag("extension:rs").unwrap(),
            parse_tag("filename:main.rs").unwrap(),
        ];
        let filter = TagFilter::default();

        let linear = partition_broad_match_tags(&loaded, &filter, None);
        assert_eq!(linear, loaded);

        let extra = [loaded[0].to_string(), loaded[1].to_string()];
        let mut saw_extra_in_front = false;
        for seed in 1..=30 {
            let random =
                partition_broad_match_tags(&loaded, &filter, Some(seed));
            assert_eq!(random.len(), 4);
            if extra.contains(&random[0].to_string()) {
                saw_extra_in_front = true;
                break;
            }
        }
        assert!(
            saw_extra_in_front,
            "extra attrs must shuffle equally with other tags"
        );
    }

    #[test]
    fn seeded_shuffle_is_deterministic_and_preserves_elements() {
        let orig: Vec<i32> = (0..16).collect();
        let mut a = orig.clone();
        let mut b = orig.clone();
        let mut c = orig.clone();

        seeded_shuffle(&mut a, 42);
        seeded_shuffle(&mut b, 42);
        seeded_shuffle(&mut c, 99);

        assert_eq!(a, b);
        assert_ne!(a, orig);
        assert_ne!(a, c);
        a.sort();
        assert_eq!(a, orig);
    }
}

mod queries {
    use super::super::{Db, Page, TagCursor, TagFilter, PAGE_SIZE, TAG_PAGE};
    use crate::domain::tags::{id_query, item_path, item_title, parse_tag};
    use std::path::{Path, PathBuf};

    use anyhow::Result;
    use ttfm::edit::confirm::{
        ConfirmPrompt, ConfirmSummary, ConflictChoice, HardlinkChoice,
        IncludeDirChoice, NonEmptyDirChoice, ReplaceChoice, TargetConflict,
    };
    use ttfm::edit::{FsMove, QueryType};
    use ttfm::itemfile::PlannedVilla;
    use ttfm::types::{ItemId, Label, Order, SType};
    use ttfm::{SearchOptions, TagType};

    struct Answer(bool, usize);

    impl ConfirmPrompt for Answer {
        fn ask_confirmation(&mut self, _: &ConfirmSummary) -> Result<bool> {
            self.1 += 1;
            Ok(self.0)
        }

        fn ask_replace_resolution(
            &mut self,
            _: &ItemId,
            _: &TagType,
            candidates: &[Label],
        ) -> Result<ReplaceChoice> {
            Ok(ReplaceChoice {
                label: candidates[0].clone(),
                for_all: true,
            })
        }

        fn ask_conflict_resolution(
            &mut self,
            _: &ItemId,
            _: &Path,
            _: TargetConflict,
        ) -> Result<ConflictChoice> {
            Ok(ConflictChoice::Skip)
        }

        fn ask_hardlink_resolution(
            &mut self,
            _: &ItemId,
            _: &[FsMove],
        ) -> Result<HardlinkChoice> {
            Ok(HardlinkChoice::All)
        }

        fn ask_mkdir_confirmation(&mut self, _: &Path) -> Result<bool> {
            Ok(true)
        }

        fn ask_index_confirmation(&mut self, _: &Path) -> Result<bool> {
            Ok(true)
        }

        fn ask_villa_confirmation(&mut self, _: &PlannedVilla) -> Result<bool> {
            Ok(true)
        }

        fn ask_non_empty_dir_delete(
            &mut self,
            _: &ItemId,
            _: &Path,
            _: usize,
        ) -> Result<NonEmptyDirChoice> {
            Ok(NonEmptyDirChoice::DeleteAll)
        }

        fn ask_include_dir(
            &mut self,
            _: &[PathBuf],
        ) -> Result<IncludeDirChoice> {
            if self.0 {
                Ok(IncludeDirChoice::Recursive)
            } else {
                Ok(IncludeDirChoice::Cancel)
            }
        }
    }

    fn names(db: &Db, query: &str) -> Vec<String> {
        db.items(query).unwrap().iter().map(item_title).collect()
    }

    #[test]
    fn search_pages_through_the_sample_files() {
        let db = Db::shared_samples();
        let options = SearchOptions {
            n: Some(10),
            offset: Some(0),
            ..Default::default()
        };
        let page = db.search("item_kind:file", options).unwrap();
        assert_eq!(page.results.len(), 10);
        assert!(page.has_more);
        assert_eq!(names(&db, "status:todo"), ["main.rs"]);
    }

    #[test]
    fn edit_applies_only_after_confirmation() {
        let db = Db::with_samples().unwrap();
        let ids: Vec<ItemId> = db
            .items("name:README.md")
            .unwrap()
            .iter()
            .map(|item| item.id)
            .collect();
        let target = id_query(&ids);
        let tag = |answer: &mut Answer| {
            db.edit(&target, Some("project:new"), QueryType::Tag, answer)
                .unwrap()
                .updated
        };
        let mut no = Answer(false, 0);
        assert_eq!(tag(&mut no), 0);
        assert!(names(&db, "project:new").is_empty());
        let mut yes = Answer(true, 0);
        assert_eq!(tag(&mut yes), 1);
        assert_eq!((no.1, yes.1), (1, 1));
        assert_eq!(names(&db, "project:new"), ["README.md"]);
    }

    #[test]
    fn untag_without_tags_deletes_the_item() {
        let db = Db::with_samples().unwrap();
        let mut yes = Answer(true, 0);
        let response = db
            .edit(
                "name:meeting.txt",
                Some("item_id:"),
                QueryType::Untag,
                &mut yes,
            )
            .unwrap();
        assert_eq!(response.deleted, 1);
        assert!(names(&db, "name:meeting.txt").is_empty());
    }

    #[test]
    fn creating_a_tag_twice_reports_it_exists() {
        let db = Db::with_samples().unwrap();
        let tag = parse_tag("project:beta").unwrap();
        assert!(db.create_tag(&tag).unwrap());
        assert!(!db.create_tag(&tag).unwrap());
        assert!(db.knows_tag(&tag));
    }

    fn texts(tags: &[ttfm::TypedTag]) -> Vec<String> {
        let mut texts: Vec<String> =
            tags.iter().map(|tag| tag.to_string()).collect();
        texts.sort();
        texts
    }

    fn every_page<T: Clone>(
        page_at: impl Fn(TagCursor) -> Page<T>,
    ) -> Vec<Vec<T>> {
        let mut pages = Vec::new();
        let mut cursor = Some(TagCursor::default());
        while let Some(at) = cursor {
            let page = page_at(at);
            assert!(page.entries.len() <= TAG_PAGE);
            cursor = page.next;
            pages.push(page.entries);
        }
        pages
    }

    #[test]
    fn created_type_is_known_and_listed() {
        let db = Db::with_samples().unwrap();
        let mood = TagType::from("mood");
        assert!(!db.knows_type(&mood));
        assert!(db.knows_type(&TagType::from("project")));
        assert!(db.knows_type(&TagType::from("size")));
        assert!(db.create_type(&mood).unwrap());
        assert!(!db.create_type(&mood).unwrap());
        assert!(db.knows_type(&mood));
        let listed = every_page(|at| db.type_page("moo", at)).concat();
        assert_eq!(listed, [mood]);
    }

    #[test]
    fn type_page_has_no_placeholder_row_after_definitions_exist() {
        let db = Db::with_samples().unwrap();
        db.create_tag(&parse_tag("status:wip").unwrap()).unwrap();
        db.create_type(&TagType::from("mood")).unwrap();
        let listed = every_page(|at| db.type_page("", at)).concat();
        let names: Vec<String> = listed.iter().map(|t| t.to_string()).collect();
        assert!(
            !names.iter().any(|n| n.eq_ignore_ascii_case("null")),
            "{names:?}"
        );
        assert!(names.contains(&"mood".to_string()));
    }

    #[test]
    fn listings_follow_a_tag_of_a_new_type_attached_after_listing() {
        let db = Db::with_samples().unwrap();
        let empty = TagFilter::default();
        let mood = TagType::from("mood");
        assert!(!db.knows_type(&mood));
        db.user_tag_page(&empty, TagCursor::default());
        db.type_page("", TagCursor::default());
        let mut yes = Answer(true, 0);
        db.edit(
            "name:README.md",
            Some("mood:calm"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        let tags = db.user_tag_page(&empty, TagCursor::default()).entries;
        assert!(texts(&tags).contains(&"mood:calm".to_string()));
        let types = every_page(|at| db.type_page("moo", at)).concat();
        assert_eq!(types, [mood.clone()]);
        assert!(db.knows_type(&mood));
    }

    #[test]
    fn db_type_properties_reflects_custom_strategy_and_bitical_type() {
        use ttfm::edit::EditStrategy;
        use ttfm::types::BiticalType;

        use crate::domain::tags::TypeProperties;

        let db = Db::with_samples().unwrap();
        let project = TagType::from("project");
        assert_eq!(
            db.type_properties(&project),
            TypeProperties {
                is_builtin: false,
                strategy: Some(EditStrategy::Append),
                data_type: Some(BiticalType::String),
            }
        );

        let mut yes = Answer(true, 0);
        db.edit(
            "type:project",
            Some("strategy:replace"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        assert_eq!(
            db.type_properties(&project),
            TypeProperties {
                is_builtin: false,
                strategy: Some(EditStrategy::Replace),
                data_type: Some(BiticalType::String),
            }
        );

        let score = TagType::from("score");
        db.create_type(&score).unwrap();
        db.edit(
            "type:score",
            Some("bitical_type:integer"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        assert_eq!(
            db.type_properties(&score),
            TypeProperties {
                is_builtin: false,
                strategy: Some(EditStrategy::Append),
                data_type: Some(BiticalType::Integer),
            }
        );
    }

    #[test]
    fn knows_attached_and_defined_tags_only() {
        let db = Db::with_samples().unwrap();
        let beta = parse_tag("project:beta").unwrap();
        assert!(db.knows_tag(&parse_tag("project:selector").unwrap()));
        assert!(!db.knows_tag(&beta));
        db.create_tag(&beta).unwrap();
        assert!(db.knows_tag(&beta));
        let spaced = parse_tag("project:\"two words\"").unwrap();
        assert!(!db.knows_tag(&spaced));
        db.create_tag(&spaced).unwrap();
        assert!(db.knows_tag(&spaced));
    }

    #[test]
    fn user_tag_page_lists_only_user_tags() {
        let db = Db::shared_samples();
        let page =
            db.user_tag_page(&TagFilter::default(), TagCursor::default());
        assert_eq!(
            texts(&page.entries),
            [
                "album:holiday",
                "project:selector",
                "status:done",
                "status:todo"
            ]
        );
        assert_eq!(page.next, None);
    }

    #[test]
    fn user_tag_page_lists_a_definition_exactly_once() {
        let db = Db::with_samples().unwrap();
        db.create_tag(&parse_tag("project:beta").unwrap()).unwrap();
        db.create_tag(&parse_tag("project:selector").unwrap())
            .unwrap();
        let page =
            db.user_tag_page(&TagFilter::default(), TagCursor::default());
        assert_eq!(
            texts(&page.entries),
            [
                "album:holiday",
                "project:beta",
                "project:selector",
                "status:done",
                "status:todo"
            ]
        );
    }

    #[test]
    fn user_tag_page_filters_by_label_or_type_text() {
        let db = Db::shared_samples();
        let by_label =
            db.user_tag_page(&TagFilter::new("", "sel"), TagCursor::default());
        assert_eq!(texts(&by_label.entries), ["project:selector"]);
        let by_type =
            db.user_tag_page(&TagFilter::new("stat", ""), TagCursor::default());
        assert_eq!(texts(&by_type.entries), ["status:done", "status:todo"]);
        let both = db
            .user_tag_page(&TagFilter::new("sta", "don"), TagCursor::default());
        assert_eq!(texts(&both.entries), ["status:done"]);
        let nothing =
            db.user_tag_page(&TagFilter::new("zzz", ""), TagCursor::default());
        assert!(nothing.entries.is_empty());
        assert_eq!(nothing.next, None);
    }

    #[test]
    fn user_tags_load_twenty_at_a_time() {
        let db = Db::with_samples().unwrap();
        for index in 0..25 {
            let tag = parse_tag(&format!("bulk:n{index:02}")).unwrap();
            db.create_tag(&tag).unwrap();
        }
        let pages =
            every_page(|at| db.user_tag_page(&TagFilter::default(), at));
        assert_eq!(pages[0].len(), TAG_PAGE);
        let all: Vec<ttfm::TypedTag> = pages.concat();
        let mut distinct = texts(&all);
        distinct.dedup();
        assert_eq!(distinct.len(), 29);
        assert_eq!(all.len(), 29);
    }

    #[test]
    fn system_tags_load_twenty_at_a_time_without_user_tags() {
        let db = Db::shared_samples();
        let first =
            db.system_tag_page(&TagFilter::default(), TagCursor::default());
        assert_eq!(first.entries.len(), TAG_PAGE);
        assert!(first.next.is_some());
        let pages =
            every_page(|at| db.system_tag_page(&TagFilter::default(), at));
        let all: Vec<ttfm::TypedTag> = pages.concat();
        let is_custom =
            |tag: &ttfm::TypedTag| matches!(tag.tag_type(), TagType::Custom(_));
        assert!(!all.iter().any(is_custom));
        let mut distinct = texts(&all);
        distinct.dedup();
        assert_eq!(distinct.len(), all.len());
        let every: Vec<ttfm::TypedTag> = db
            .items("tag:*")
            .unwrap()
            .iter()
            .filter_map(|item| parse_tag(&item_title(item)))
            .filter(|tag| !is_custom(tag))
            .collect();
        let all_texts = texts(&all);
        for tag in &every {
            assert!(
                all_texts.contains(&tag.to_string()),
                "missing partition tag {tag}"
            );
        }
        assert!(all_texts.contains(&"item_kind:file".to_string()));
        assert!(all_texts.contains(&"origin:file".to_string()));
        assert!(all_texts.contains(&"rank:0".to_string()));
        assert!(all_texts.iter().any(|s| s.starts_with("item_id:")));
        assert!(all_texts.iter().any(|s| s.starts_with("size:")));
        assert!(all_texts.iter().any(|s| s.starts_with("mtime:")));
    }

    #[test]
    fn system_tag_page_filters_by_text() {
        let db = Db::shared_samples();
        let by_type = TagFilter::new("extension", "");
        let found =
            texts(&every_page(|at| db.system_tag_page(&by_type, at)).concat());
        assert!(found.contains(&"extension:rs".to_string()), "{found:?}");
        assert!(found.iter().all(|text| text.starts_with("extension:")));
        let both = TagFilter::new("ext", "to");
        let found =
            texts(&every_page(|at| db.system_tag_page(&both, at)).concat());
        assert_eq!(found, ["extension:toml"]);
        let by_label = TagFilter::new("", "toml");
        let found =
            texts(&every_page(|at| db.system_tag_page(&by_label, at)).concat());
        assert!(found.contains(&"extension:toml".to_string()), "{found:?}");
        assert!(found.iter().all(|text| text.contains("toml")), "{found:?}");
    }

    #[test]
    fn types_load_twenty_at_a_time_and_filter_by_text() {
        let db = Db::shared_samples();
        let pages = every_page(|at| db.type_page("", at));
        assert_eq!(pages[0].len(), TAG_PAGE);
        let all: Vec<String> =
            pages.concat().iter().map(|t| t.to_string()).collect();
        assert_eq!(all.len(), db.items("type:*").unwrap().len());
        assert!(all.contains(&"project".to_string()));
        let found = every_page(|at| db.type_page("stat", at)).concat();
        let found: Vec<String> = found.iter().map(|t| t.to_string()).collect();
        assert_eq!(found, ["status"]);
    }

    #[test]
    fn operand_candidates_list_user_tags_before_every_type() {
        let db = Db::shared_samples();
        let all = db.operand_candidates("");
        let user = [
            "album:holiday",
            "project:selector",
            "status:done",
            "status:todo",
        ];
        assert_eq!(&all[..4], user, "{all:?}");
        for tag_type in ["name:", "size:", "project:"] {
            assert!(all.contains(&tag_type.to_string()), "{all:?}");
        }
        assert_eq!(db.operand_candidates("project:"), ["project:selector"]);
    }

    #[test]
    fn operand_candidates_follow_a_comparison_operator() {
        let db = Db::shared_samples();
        let sizes = db.operand_candidates("size:>");
        assert!(!sizes.is_empty());
        assert!(sizes.iter().all(|s| s.starts_with("size:>")), "{sizes:?}");
        let times = db.operand_candidates("mtime:<");
        assert!(times.contains(&"mtime:<today".to_string()), "{times:?}");
    }

    #[test]
    fn ids_cover_registered_files_only() {
        let db = Db::shared_samples();
        let found = db.items("name:main.rs").unwrap();
        let path = item_path(&found[0]).unwrap();
        let ids = db.ids_of(&[path, "/nowhere/unknown.bin".into()]).unwrap();
        assert_eq!(ids, [found[0].id]);
    }

    #[test]
    fn candidates_complete_labels_and_types() {
        let db = Db::shared_samples();
        let labels = db.panel_candidates("status:do");
        assert!(labels.contains(&"status:done".to_string()), "{labels:?}");
        let types = db.panel_candidates("sta");
        assert!(types.iter().any(|t| t.starts_with("status")), "{types:?}");
        let all = db.panel_candidates("status:");
        assert!(all.contains(&"status:todo".to_string()), "{all:?}");
    }

    #[test]
    fn cached_star_paging_serves_subsequent_pages_immediately() {
        let db = Db::shared_samples();
        let page_opts = |offset| SearchOptions {
            n: Some(PAGE_SIZE),
            offset: Some(offset),
            order: vec![Order::desc(SType::Rank)],
            ..Default::default()
        };
        let p0 = db.search("*:*", page_opts(0)).unwrap();
        assert_eq!(p0.results.len(), PAGE_SIZE);
        assert!(p0.has_more);

        let p1 = db.search("*:*", page_opts(PAGE_SIZE)).unwrap();
        assert_eq!(p1.results.len(), PAGE_SIZE);
        assert!(p1.has_more);
        assert!(p1.results.iter().all(|i| !p0.results.contains(i)));
        let p0_again = db.search("*:*", page_opts(0)).unwrap();
        assert_eq!(p0_again.results, p0.results);
    }

    #[test]
    fn deleting_or_replacing_tag_with_brackets_does_not_affect_sibling_tag() {
        let db = Db::with_samples().unwrap();
        let mut yes = Answer(true, 0);
        db.edit(
            "name:README.md",
            Some("project:\"a\\[1\\]\""),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        db.edit(
            "name:design.md",
            Some("project:a1"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        let bracket_tag = ttfm::TypedTag::new("project", "a[1]");
        let plan = db.plan_delete_tags(&[bracket_tag.clone()]).unwrap();
        assert_eq!(plan.affected_items, 1);

        db.delete_library_tags(&[bracket_tag]).unwrap();
        let remaining = names(&db, "project:a1");
        assert_eq!(remaining, ["design.md"]);
    }

    #[test]
    fn delete_library_types_rejects_unsafe_wildcard_or_spaced_names() {
        let db = Db::with_samples().unwrap();
        assert!(db.plan_delete_types(&[TagType::from("pro*")]).is_err());
        assert!(db.delete_library_types(&[TagType::from("pro*")]).is_err());
        assert!(db
            .delete_library_types(&[TagType::from("two words")])
            .is_err());
        assert!(db.untag_items_types(&[], &[TagType::from("pro*")]).is_err());
    }

    #[test]
    fn search_past_end_returns_empty_with_no_more() {
        let db = Db::shared_samples();
        let res = db
            .search(
                "status:todo",
                SearchOptions {
                    n: Some(10),
                    offset: Some(99),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(res.results.is_empty());
        assert!(!res.has_more);
    }

    #[test]
    fn search_cache_invalidates_after_edit_and_create_tag() {
        let db = Db::with_samples().unwrap();
        assert!(names(&db, "project:new").is_empty());

        let ids: Vec<ItemId> = db
            .items("name:README.md")
            .unwrap()
            .iter()
            .map(|item| item.id)
            .collect();
        let mut yes = Answer(true, 0);
        db.edit(
            &id_query(&ids),
            Some("project:new"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        assert_eq!(names(&db, "project:new"), ["README.md"]);

        let tag = parse_tag("project:beta").unwrap();
        assert!(!db.knows_tag(&tag));
        assert!(db.create_tag(&tag).unwrap());
        assert!(db.knows_tag(&tag));
    }

    #[test]
    fn escape_ttql_quoted_handles_quotes_backslashes_and_glob_meta() {
        use super::super::escape_ttql_quoted;

        assert_eq!(escape_ttql_quoted("a\"b\\c", false), "a\\\"b\\\\c");
        assert_eq!(escape_ttql_quoted("a*b?[c]", false), "a*b?[c]");
        assert_eq!(escape_ttql_quoted("a\nb\rc\td", false), "a\\nb\\rc\\td");
        assert_eq!(
            escape_ttql_quoted("a\\b*?[c]", true),
            "a\\\\\\\\b\\*\\?\\[c\\]"
        );
        assert_eq!(escape_ttql_quoted("a\"b", true), "a\\\"b");
    }

    #[test]
    fn tag_exact_and_glob_queries_format_ttql_selectors() {
        use super::super::{tag_exact_query, tag_glob_query};

        let spaced = parse_tag("project:\"two words\"").unwrap();
        assert_eq!(tag_exact_query(&spaced), "tag:\"project:two words\"");

        let quoted = parse_tag("project:\"say \\\"hi\\\"\"").unwrap();
        assert_eq!(tag_exact_query(&quoted), "tag:\"project:say \\\"hi\\\"\"");

        assert_eq!(tag_glob_query("project", ""), "tag:\"project:*\"");
        assert_eq!(
            tag_glob_query("project", "a*b[1]"),
            "tag:\"project:*a\\*b\\[1\\]*\""
        );
        assert_eq!(
            tag_glob_query("project", "c:\\dir"),
            "tag:\"project:*c:\\\\\\\\dir*\""
        );
    }

    #[test]
    fn parse_tag_row_handles_typed_labels_spaces_quotes_and_empty() {
        use super::super::parse_tag_row;

        assert_eq!(parse_tag_row("is_dir:true"), parse_tag("is_dir:true"));
        assert_eq!(
            parse_tag_row("project:two words").unwrap().to_string(),
            "project:two words"
        );
        assert_eq!(
            parse_tag_row("project:say \"hi\"").unwrap().to_string(),
            "project:say \"hi\""
        );
        assert_eq!(parse_tag_row("project:"), None);
        assert_eq!(parse_tag_row("no_colon"), None);
    }

    #[test]
    fn partition_origins_counts_valid_origins_and_refreshes_on_create() {
        let db = Db::with_samples().unwrap();
        assert_eq!(db.partition_origins("project"), 1);
        assert_eq!(db.partition_origins("extension"), 1);
        assert_eq!(db.partition_origins("brandnew"), 0);
        assert_eq!(db.partition_origins("size"), 0);

        let created = parse_tag("brandnew:v1").unwrap();
        assert!(db.create_tag(&created).unwrap());
        assert_eq!(db.partition_origins("brandnew"), 1);
    }

    #[test]
    fn partition_sources_orders_and_filters_user_and_system_partitions() {
        let db = Db::with_samples().unwrap();
        let user = db.partition_sources(true, &TagFilter::default());
        assert_eq!(
            user,
            ["tag:\"album:*\"", "tag:\"project:*\"", "tag:\"status:*\""]
        );

        let user_filtered =
            db.partition_sources(true, &TagFilter::new("pro", "sel"));
        assert_eq!(user_filtered, ["tag:\"project:*sel*\""]);

        let sys_filtered =
            db.partition_sources(false, &TagFilter::new("ext", "to"));
        assert_eq!(sys_filtered, ["tag:\"extension:*to*\""]);

        let sys_all = db.partition_sources(false, &TagFilter::default());
        assert!(!sys_all.iter().any(|q| q.contains("project:")));

        let extra = parse_tag("alpha_tag:v1").unwrap();
        assert!(db.create_tag(&extra).unwrap());
        let user_after = db.partition_sources(true, &TagFilter::default());
        assert_eq!(user_after[..2], ["tag:\"album:*\"", "tag:\"alpha_tag:*\""]);
    }

    #[test]
    fn type_page_and_knows_type_ignore_null_and_paginate_at_tag_page() {
        let db = Db::with_samples().unwrap();
        let mood = TagType::from("mood");
        assert!(!db.knows_type(&mood));
        assert!(db.create_type(&mood).unwrap());
        assert!(!db.create_type(&mood).unwrap());
        assert!(db.knows_type(&mood));
        assert!(db.knows_type(&TagType::from("size")));
        assert!(!db.knows_type(&TagType::from("null")));
        assert!(!db.knows_type(&TagType::from("NULL")));

        for index in 0..TAG_PAGE {
            let extra = TagType::from(format!("tpage{index:02}"));
            assert!(db.create_type(&extra).unwrap());
        }
        let exact = db.type_page("tpage", TagCursor::default());
        assert_eq!(exact.entries.len(), TAG_PAGE);
        assert_eq!(exact.next, None);

        assert!(db.create_type(&TagType::from("tpage20")).unwrap());
        let first = db.type_page("tpage", TagCursor::default());
        assert_eq!(first.entries.len(), TAG_PAGE);
        let second = db.type_page("tpage", first.next.unwrap());
        assert_eq!(second.entries.len(), 1);
        assert_eq!(second.next, None);
    }

    #[test]
    fn lookup_tag_kind_and_knows_tag_distinguish_defined_attached_and_excluded()
    {
        use ttfm::ItemKind;

        let db = Db::with_samples().unwrap();
        let selector = parse_tag("project:selector").unwrap();
        let missing = parse_tag("brandnew:missing").unwrap();
        let part_miss = parse_tag("project:missing").unwrap();

        assert_eq!(db.lookup_tag_kind(&missing), None);
        assert_eq!(db.lookup_tag_kind(&part_miss), None);
        assert_eq!(db.lookup_tag_kind(&selector), Some(ItemKind::Volatile));
        assert!(db.knows_tag(&selector));
        assert!(!db.knows_tag(&missing));
        assert!(!db.knows_tag(&part_miss));

        assert!(db.create_tag(&selector).unwrap());
        assert!(!db.create_tag(&selector).unwrap());
        assert!(db.knows_tag(&selector));

        let spaced = parse_tag("project:\"two words\"").unwrap();
        assert!(db.create_tag(&spaced).unwrap());
        assert!(!db.create_tag(&spaced).unwrap());
        assert_eq!(db.lookup_tag_kind(&spaced), Some(ItemKind::Tag));
        assert!(db.knows_tag(&spaced));

        assert!(db.knows_tag(&parse_tag("size:20").unwrap()));
        assert!(!db.knows_tag(&parse_tag("size:999999").unwrap()));
    }

    #[test]
    fn knows_tag_escapes_glob_metacharacters_when_checking_exact_match() {
        let db = Db::with_samples().unwrap();
        let ids: Vec<ItemId> = db
            .items("name:main.rs")
            .unwrap()
            .iter()
            .map(|item| item.id)
            .collect();
        let mut yes = Answer(true, 0);
        db.edit(
            &id_query(&ids),
            Some("project:\"a1\""),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        let bracketed = parse_tag("project:\"a[1]\"").unwrap();
        assert!(db.create_tag(&bracketed).unwrap());
        assert!(db.knows_tag(&bracketed));
        assert!(!db.knows_tag(&parse_tag("project:\"a[2]\"").unwrap()));
        assert!(!db.knows_tag(&parse_tag("project:\"xa[1]\"").unwrap()));
    }

    #[test]
    fn user_tag_page_lists_defined_spaced_tags_and_literal_filters() {
        let db = Db::with_samples().unwrap();
        let spaced = parse_tag("project:\"two words\"").unwrap();
        let bracketed = parse_tag("project:\"a[1]\"").unwrap();
        let plain = parse_tag("project:a1").unwrap();
        assert!(db.create_tag(&spaced).unwrap());
        assert!(db.create_tag(&bracketed).unwrap());
        assert!(db.create_tag(&plain).unwrap());

        let all = every_page(|at| db.tag_page(true, &TagFilter::default(), at));
        let listed = texts(&all.concat());
        assert!(
            listed.contains(&"project:two words".to_string()),
            "{listed:?}"
        );
        assert!(listed.contains(&"project:a[1]".to_string()), "{listed:?}");

        let by_space = every_page(|at| {
            db.user_tag_page(&TagFilter::new("", "two words"), at)
        });
        assert_eq!(texts(&by_space.concat()), ["project:two words"]);

        let by_bracket = every_page(|at| {
            db.user_tag_page(&TagFilter::new("project", "a[1]"), at)
        });
        assert_eq!(texts(&by_bracket.concat()), ["project:a[1]"]);

        let empty = db.user_tag_page(
            &TagFilter::new("no_such_type", ""),
            TagCursor::default(),
        );
        assert!(empty.entries.is_empty());
        assert_eq!(empty.next, None);
    }

    #[test]
    fn system_tag_page_handles_glob_meta_filters_and_unknown_types() {
        let db = Db::shared_samples();
        let rs_names = every_page(|at| {
            db.tag_page(false, &TagFilter::new("filename", ".rs"), at)
        });
        assert_eq!(
            texts(&rs_names.concat()),
            ["filename:main.rs", "filename:ui.rs"]
        );

        let bracket = every_page(|at| {
            db.system_tag_page(&TagFilter::new("extension", "["), at)
        });
        assert!(bracket.concat().is_empty());

        let unknown = db.system_tag_page(
            &TagFilter::new("no_such_type", ""),
            TagCursor::default(),
        );
        assert!(unknown.entries.is_empty());
        assert_eq!(unknown.next, None);
    }

    #[test]
    fn system_tag_page_lists_fixed_intrinsic_and_nonzero_rank_fast() {
        let db = Db::with_samples().unwrap();
        let kind_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("item_kind", ""), at)
            })
            .concat(),
        );
        assert!(kind_tags.contains(&"item_kind:file".to_string()));

        let origin_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("origin", ""), at)
            })
            .concat(),
        );
        assert!(origin_tags.contains(&"origin:file".to_string()));

        let id_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("item_id", ""), at)
            })
            .concat(),
        );
        assert!(!id_tags.is_empty());
        assert!(id_tags.iter().all(|s| s.starts_with("item_id:")));

        let size_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("size", ""), at)
            })
            .concat(),
        );
        assert!(!size_tags.is_empty());

        let mtime_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("mtime", ""), at)
            })
            .concat(),
        );
        assert!(!mtime_tags.is_empty());

        let mut yes = Answer(true, 0);
        db.edit("name:main.rs", Some("rank:7"), QueryType::Tag, &mut yes)
            .unwrap();
        let ranks = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("rank", ""), at)
            })
            .concat(),
        );
        assert!(ranks.contains(&"rank:0".to_string()), "{ranks:?}");
        assert!(ranks.contains(&"rank:7".to_string()), "{ranks:?}");

        let non_num = TagFilter::new("", "toml");
        let sources = db.partition_sources(false, &non_num);
        assert!(!sources.iter().any(|s| {
            s.starts_with("item_id:")
                || s.starts_with("size:")
                || s.starts_with("mtime:")
                || s.starts_with("rank:")
        }));
        let found =
            texts(&every_page(|at| db.system_tag_page(&non_num, at)).concat());
        assert!(found.contains(&"extension:toml".to_string()));
    }

    #[test]
    fn tag_filter_exact_match_rules() {
        let todo = parse_tag("status:todo").unwrap();
        let status = TagType::from("status");
        let name = TagType::from("name");
        let filename = TagType::from("filename");

        let empty = TagFilter::default();
        assert!(empty.is_empty());
        assert!(!empty.is_exact_tag(&todo));
        assert!(!empty.is_exact_type(&status));

        let kind_only = TagFilter::new("name", "");
        assert!(!kind_only.is_empty());
        assert!(kind_only.is_exact_type(&name));
        assert!(!kind_only.is_exact_type(&filename));
        assert!(kind_only.is_exact_tag(&parse_tag("name:main.rs").unwrap()));
        assert!(
            !kind_only.is_exact_tag(&parse_tag("filename:main.rs").unwrap())
        );

        let label_only = TagFilter::new("", "todo");
        assert!(label_only.is_exact_tag(&todo));
        assert!(
            !label_only.is_exact_tag(&parse_tag("status:todo_extra").unwrap())
        );
        assert!(!label_only.is_exact_type(&status));

        let both = TagFilter::new("status", "todo");
        assert!(both.is_exact_tag(&todo));
        assert!(!both.is_exact_tag(&parse_tag("status:todo_extra").unwrap()));
        assert!(!both.is_exact_tag(&parse_tag("project:todo").unwrap()));
        assert!(both.is_exact_type(&status));
    }

    #[test]
    fn type_page_places_exact_match_first() {
        let db = Db::shared_samples();
        let page = db.type_page("name", TagCursor::default());
        assert_eq!(page.entries.first(), Some(&TagType::from("name")));
        assert!(page.entries.contains(&TagType::from("filename")));

        let ordered = every_page(|at| db.type_page("name", at)).concat();
        assert_eq!(ordered.first(), Some(&TagType::from("name")));
        assert!(ordered.contains(&TagType::from("filename")));
    }

    #[test]
    fn tag_pages_place_exact_matches_first_without_duplicates_and_stay_fast() {
        use std::collections::BTreeSet;

        let db = Db::with_samples().unwrap();

        // 1. Type-only filter places exact type (`name:*`) before `filename:*`.
        let name_tags = every_page(|at| {
            db.system_tag_page(&TagFilter::new("name", ""), at)
        })
        .concat();
        let first_filename = name_tags
            .iter()
            .position(|t| t.tag_type().to_string() == "filename")
            .expect("filename:* partial matches must exist");
        assert!(first_filename > 0);
        assert!(name_tags[..first_filename]
            .iter()
            .all(|t| t.tag_type().to_string() == "name"));
        let unique_name: BTreeSet<String> =
            name_tags.iter().map(|t| t.to_string()).collect();
        assert_eq!(unique_name.len(), name_tags.len());

        // 2. Both kind + label uses exact dictionary source first, no dupes.
        let todo_extra = parse_tag("status:todo_extra").unwrap();
        let proj_todo = parse_tag("project:todo_list").unwrap();
        assert!(db.create_tag(&todo_extra).unwrap());
        assert!(db.create_tag(&proj_todo).unwrap());

        let both_filter = TagFilter::new("status", "todo");
        let sources = db.partition_sources(true, &both_filter);
        assert_eq!(
            sources.first().map(String::as_str),
            Some("tag:\"status:todo\"")
        );
        let status_todo_tags: Vec<String> =
            every_page(|at| db.user_tag_page(&both_filter, at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(
            status_todo_tags,
            vec!["status:todo".to_string(), "status:todo_extra".to_string()]
        );

        // 3. Label-only puts exact label ahead of partial matches, no dupes.
        let label_tags: Vec<String> =
            every_page(|at| db.user_tag_page(&TagFilter::new("", "todo"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(label_tags.first().map(String::as_str), Some("status:todo"));
        assert!(label_tags.contains(&"status:todo_extra".to_string()));
        assert!(label_tags.contains(&"project:todo_list".to_string()));
        let unique_lbl: BTreeSet<&String> = label_tags.iter().collect();
        assert_eq!(unique_lbl.len(), label_tags.len());
    }

    #[test]
    fn tag_filter_parse_and_classify_type_handle_single_and_colon_queries() {
        use super::super::TypeMatch;

        assert_eq!(TagFilter::parse(""), TagFilter::default());
        assert_eq!(TagFilter::parse(" * "), TagFilter::default());
        assert_eq!(TagFilter::parse("todo"), TagFilter::any("todo"));
        assert_eq!(
            TagFilter::parse("status:todo"),
            TagFilter::new("status", "todo")
        );
        assert_eq!(TagFilter::parse("status:"), TagFilter::new("status", ""));
        assert_eq!(TagFilter::parse(":todo"), TagFilter::new("", "todo"));
        assert_eq!(TagFilter::parse("status:*"), TagFilter::new("status", ""));

        let stat = TagFilter::parse("status");
        assert!(stat.admits(&parse_tag("status:done").unwrap()));
        assert!(stat.admits(&parse_tag("note:status").unwrap()));
        assert!(!stat.admits(&parse_tag("project:selector").unwrap()));
        assert_eq!(
            stat.classify_type(&TagType::from("status")),
            TypeMatch::Exact
        );
        assert_eq!(
            stat.classify_type(&TagType::from("status_v2")),
            TypeMatch::Direct
        );
        assert_eq!(
            stat.classify_type(&TagType::from("project")),
            TypeMatch::Indirect
        );

        let colon = TagFilter::parse("status:todo");
        assert_eq!(
            colon.classify_type(&TagType::from("status")),
            TypeMatch::Exact
        );
        let label_only = TagFilter::parse(":todo");
        assert_eq!(
            label_only.classify_type(&TagType::from("status")),
            TypeMatch::Indirect
        );
    }

    #[test]
    fn system_tag_page_includes_meta_wildcard_tags_and_filters_them() {
        use std::collections::BTreeSet;

        let db = Db::shared_samples();
        let p1 =
            db.system_tag_page(&TagFilter::default(), TagCursor::default());
        let first_two: Vec<String> =
            p1.entries.iter().take(2).map(|t| t.to_string()).collect();
        assert_eq!(first_two, ["tag:*", "type:*"]);

        let all: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::default(), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert!(all.contains(&"tag:*".to_string()));
        assert!(all.contains(&"type:*".to_string()));

        let tag_hits: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::parse("tag"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(tag_hits.first().map(String::as_str), Some("tag:*"));

        let type_hits: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::parse("type"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(type_hits.first().map(String::as_str), Some("type:*"));

        let star_hits: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::parse("type:"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(star_hits, vec!["type:*".to_string()]);

        let any_todo: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::parse("toml"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert!(any_todo.contains(&"extension:toml".to_string()));
        assert!(!any_todo.contains(&"tag:*".to_string()));
        let unique: BTreeSet<&String> = all.iter().collect();
        assert_eq!(unique.len(), all.len());
    }

    #[test]
    fn type_entry_page_splits_user_system_and_orders_exact_direct_indirect() {
        use super::super::TypeMatch;

        let db = Db::with_samples().unwrap();
        db.create_type(&TagType::from("todo_list")).unwrap();

        let user_all = every_page(|at| {
            db.type_entry_page(true, &TagFilter::default(), at)
        })
        .concat();
        assert!(user_all
            .iter()
            .any(|e| e.tag_type == TagType::from("project")));
        assert!(!user_all
            .iter()
            .any(|e| e.tag_type == TagType::from("extension")));

        let sys_all = every_page(|at| {
            db.type_entry_page(false, &TagFilter::default(), at)
        })
        .concat();
        assert!(sys_all
            .iter()
            .any(|e| e.tag_type == TagType::from("extension")));
        assert!(!sys_all
            .iter()
            .any(|e| e.tag_type == TagType::from("project")));

        let todo_entries = every_page(|at| {
            db.type_entry_page(true, &TagFilter::parse("todo"), at)
        })
        .concat();
        let todo_idx = todo_entries
            .iter()
            .position(|e| e.tag_type == TagType::from("todo_list"))
            .expect("direct type match must appear even with 0 tags");
        let status_idx = todo_entries
            .iter()
            .position(|e| e.tag_type == TagType::from("status"))
            .expect("indirect type via status:todo must appear");
        assert!(todo_idx < status_idx);
        assert_eq!(todo_entries[todo_idx].match_kind, TypeMatch::Direct);
        assert_eq!(todo_entries[status_idx].match_kind, TypeMatch::Indirect);

        let name_entries = every_page(|at| {
            db.type_entry_page(false, &TagFilter::parse("name"), at)
        })
        .concat();
        assert_eq!(name_entries[0].tag_type, TagType::from("name"));
        assert_eq!(name_entries[0].match_kind, TypeMatch::Exact);
        let fname = name_entries
            .iter()
            .find(|e| e.tag_type == TagType::from("filename"))
            .unwrap();
        assert_eq!(fname.match_kind, TypeMatch::Direct);
    }

    #[test]
    fn tag_filter_is_narrowing_of_checks_subset_inclusion() {
        let empty = TagFilter::default();
        let any_to = TagFilter::parse("to");
        let any_todo = TagFilter::parse("todo");
        let kind_stat = TagFilter::parse("status:");
        let colon_todo = TagFilter::parse("status:todo");
        let colon_proj = TagFilter::parse("project:todo");

        assert!(empty.is_narrowing_of(&empty));
        assert!(any_to.is_narrowing_of(&empty));
        assert!(colon_todo.is_narrowing_of(&empty));
        assert!(!empty.is_narrowing_of(&any_to));

        assert!(any_todo.is_narrowing_of(&any_to));
        assert!(!any_to.is_narrowing_of(&any_todo));
        assert!(colon_todo.is_narrowing_of(&any_to));
        assert!(colon_todo.is_narrowing_of(&TagFilter::parse("stat")));
        assert!(!any_todo.is_narrowing_of(&kind_stat));

        assert!(colon_todo.is_narrowing_of(&kind_stat));
        assert!(colon_todo.is_narrowing_of(&TagFilter::new("status", "to")));
        assert!(colon_todo.is_narrowing_of(&TagFilter::new("stat", "to")));
        assert!(!colon_todo.is_narrowing_of(&colon_proj));
        assert!(!TagFilter::new("status", "to").is_narrowing_of(&colon_todo));
    }

    #[test]
    fn filtered_tag_search_uses_constant_cross_queries_and_caches_toggles() {
        let db = Db::with_samples().unwrap();
        for index in 0..15 {
            let tag = parse_tag(&format!("bulk{index:02}:alpha")).unwrap();
            assert!(db.create_tag(&tag).unwrap());
        }
        assert!(db.create_tag(&parse_tag("bulk00:needle").unwrap()).unwrap());
        assert!(db
            .create_tag(&parse_tag("other:needle_extra").unwrap())
            .unwrap());

        let filter = TagFilter::parse("needle");
        db.reset_tag_query_count();
        let user = db.user_tag_page(&filter, TagCursor::default());
        let user_queries = db.tag_query_count();
        let user_strs: Vec<String> =
            user.entries.iter().map(|t| t.to_string()).collect();
        assert_eq!(user_strs, ["bulk00:needle", "other:needle_extra"]);
        assert!(
            user_queries <= 2,
            "expected <= 2 cross-partition queries, got {user_queries}"
        );

        db.reset_tag_query_count();
        let _sys = db.system_tag_page(&filter, TagCursor::default());
        let sys_queries = db.tag_query_count();
        assert!(
            sys_queries <= 4,
            "sys search must reuse dict cache + probes: {sys_queries}"
        );

        db.reset_tag_query_count();
        let user_types =
            db.type_entry_page(true, &filter, TagCursor::default());
        let sys_types =
            db.type_entry_page(false, &filter, TagCursor::default());
        let user_again = db.user_tag_page(&filter, TagCursor::default());
        assert_eq!(db.tag_query_count(), 0);
        assert_eq!(user_again.entries, user.entries);
        let type_names: Vec<String> = user_types
            .entries
            .iter()
            .map(|e| e.tag_type.to_string())
            .collect();
        assert_eq!(type_names, ["bulk00", "other"]);
        assert!(sys_types.entries.is_empty());
    }

    #[test]
    fn narrowing_completed_filter_uses_zero_db_queries_and_invalidates_on_write(
    ) {
        let db = Db::with_samples().unwrap();
        let broad = TagFilter::parse("to");
        let broad_page = db.user_tag_page(&broad, TagCursor::default());
        assert_eq!(broad_page.next, None);

        db.reset_tag_query_count();
        let mid =
            db.user_tag_page(&TagFilter::parse("tod"), TagCursor::default());
        let narrow =
            db.user_tag_page(&TagFilter::parse("todo"), TagCursor::default());
        assert_eq!(db.tag_query_count(), 0);
        assert_eq!(
            mid.entries
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>(),
            ["status:todo"]
        );
        assert_eq!(
            narrow
                .entries
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>(),
            ["status:todo"]
        );

        let todo_new = parse_tag("status:todo_new").unwrap();
        assert!(db.create_tag(&todo_new).unwrap());
        let after =
            db.user_tag_page(&TagFilter::parse("todo"), TagCursor::default());
        assert_eq!(
            after
                .entries
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>(),
            ["status:todo", "status:todo_new"]
        );
    }

    #[test]
    fn type_entry_page_paginates_over_twenty_and_avoids_full_system_scan() {
        use super::super::TypeMatch;

        let db = Db::with_samples().unwrap();
        db.create_type(&TagType::from("marker_a")).unwrap();
        db.create_type(&TagType::from("marker_b")).unwrap();
        for index in 0..25 {
            let tag = parse_tag(&format!("ind{index:02}:marker")).unwrap();
            assert!(db.create_tag(&tag).unwrap());
        }

        let filter = TagFilter::parse("marker");
        let p1 = db.type_entry_page(true, &filter, TagCursor::default());
        assert_eq!(p1.entries.len(), TAG_PAGE);
        assert_eq!(p1.entries[0].tag_type, TagType::from("marker_a"));
        assert_eq!(p1.entries[0].match_kind, TypeMatch::Direct);
        assert_eq!(p1.entries[1].tag_type, TagType::from("marker_b"));
        assert_eq!(p1.entries[1].match_kind, TypeMatch::Direct);
        assert!(p1.entries[2..]
            .iter()
            .all(|e| e.match_kind == TypeMatch::Indirect));
        assert!(p1.next.is_some());

        let p2 = db.type_entry_page(true, &filter, p1.next.unwrap());
        assert_eq!(p2.entries.len(), 7);
        assert!(p2
            .entries
            .iter()
            .all(|e| e.match_kind == TypeMatch::Indirect));
        assert_eq!(p2.next, None);

        let note_filter = TagFilter::parse("note");
        let tag_p1 = db.system_tag_page(&note_filter, TagCursor::default());
        assert_eq!(tag_p1.entries.len(), TAG_PAGE);
        assert!(tag_p1.next.is_some());

        db.reset_tag_query_count();
        let sys_p1 =
            db.type_entry_page(false, &note_filter, TagCursor::default());
        assert_eq!(db.tag_query_count(), 0);
        assert!(!sys_p1.entries.is_empty());
        assert!(sys_p1.next.is_some());

        let all_sys =
            every_page(|at| db.type_entry_page(false, &note_filter, at))
                .concat();
        let sys_names: Vec<String> =
            all_sys.iter().map(|e| e.tag_type.to_string()).collect();
        for expected in ["filename", "name", "parentdir", "path", "stem"] {
            assert!(
                sys_names.contains(&expected.to_string()),
                "missing {expected} in {sys_names:?}"
            );
        }
    }

    #[test]
    fn extra_system_attrs_searchable_without_duplicate_integer_scan() {
        let db = Db::shared_samples();
        let zero = TagFilter::parse("0");
        db.reset_tag_query_count();
        let page = db.system_tag_page(&zero, TagCursor::default());
        let zero_queries = db.tag_query_count();
        assert_eq!(page.entries.first(), Some(&parse_tag("rank:0").unwrap()));
        assert!(
            zero_queries <= 10,
            "page 1 numeric filter must avoid full scans: {zero_queries}"
        );

        let file = TagFilter::parse("file");
        db.reset_tag_query_count();
        let file_p1 = db.system_tag_page(&file, TagCursor::default());
        let p1_queries = db.tag_query_count();
        assert!(
        p1_queries <= 12,
        "string projection probes must avoid duplicate passes: {p1_queries}"
    );
        assert!(file_p1
            .entries
            .iter()
            .any(|t| t.to_string() == "item_kind:file"));
        assert!(file_p1
            .entries
            .iter()
            .any(|t| t.to_string() == "origin:file"));
    }

    #[test]
    fn plan_and_delete_library_tags_untags_items_and_removes_stored_defs() {
        let db = Db::with_samples().unwrap();
        let files = db.items("item_kind:file").unwrap();
        assert!(files.len() >= 2);
        let q_two = id_query(&[files[0].id, files[1].id]);
        let q_one = id_query(&[files[0].id]);

        // Case 1: Volatile-only tag attached to 2 items.
        let vol = parse_tag("libtag:vol").unwrap();
        db.edit(
            &q_two,
            Some("libtag:vol"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();
        let sum1 = db.plan_delete_tags(&[vol.clone()]).unwrap();
        assert_eq!(sum1.affected_items, 2);
        assert_eq!(sum1.stored_tag_defs, 0);
        let res1 = db.delete_library_tags(&[vol.clone()]).unwrap();
        assert!(res1.untagged_items >= 2);
        assert_eq!(res1.deleted_defs, 0);
        assert!(db.items("libtag:vol").unwrap().is_empty());
        assert!(db
            .user_tag_page(
                &TagFilter::parse("libtag:vol"),
                TagCursor::default()
            )
            .entries
            .is_empty());

        // Case 2: Stored unused tag (create_tag).
        let stored_only = parse_tag("libtag:stored").unwrap();
        assert!(db.create_tag(&stored_only).unwrap());
        let sum2 = db.plan_delete_tags(&[stored_only.clone()]).unwrap();
        assert_eq!(sum2.affected_items, 0);
        assert_eq!(sum2.stored_tag_defs, 1);
        let res2 = db.delete_library_tags(&[stored_only.clone()]).unwrap();
        assert_eq!(res2.untagged_items, 0);
        assert_eq!(res2.deleted_defs, 1);
        assert!(db.find_tag_item(&stored_only).is_none());
        assert!(db
            .user_tag_page(
                &TagFilter::parse("libtag:stored"),
                TagCursor::default()
            )
            .entries
            .is_empty());

        // Case 3 & 4: Attached + Stored tag and shared item count dedup.
        let t_a = parse_tag("libtag:both_a").unwrap();
        let t_b = parse_tag("libtag:both_b").unwrap();
        assert!(db.create_tag(&t_a).unwrap());
        db.edit(
            &q_two,
            Some("libtag:both_a"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();
        db.edit(
            &q_one,
            Some("libtag:both_b"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();
        let sum3 = db
            .plan_delete_tags(&[t_a.clone(), t_b.clone(), t_a.clone()])
            .unwrap();
        assert_eq!(sum3.affected_items, 2);
        assert_eq!(sum3.stored_tag_defs, 1);
        let res3 = db.delete_library_tags(&[t_a.clone(), t_b.clone()]).unwrap();
        assert!(res3.untagged_items >= 3);
        assert_eq!(res3.deleted_defs, 1);
        assert!(db.items("libtag:*").unwrap().is_empty());
        assert!(db.find_tag_item(&t_a).is_none());

        // Case 5: Rejects system / wildcard tags.
        for bad in ["size:10", "name:foo", "tag:*"] {
            let tag = parse_tag(bad).unwrap();
            assert!(db.plan_delete_tags(&[tag.clone()]).is_err(), "{bad}");
            assert!(db.delete_library_tags(&[tag]).is_err(), "{bad}");
        }
    }

    #[test]
    fn plan_and_delete_library_types_untags_items_and_removes_tag_and_type_defs(
    ) {
        let db = Db::with_samples().unwrap();
        let files = db.items("item_kind:file").unwrap();
        let q_two = id_query(&[files[0].id, files[1].id]);
        let q_one = id_query(&[files[0].id]);

        let kind = TagType::from("workkind");
        let attached_a = parse_tag("workkind:one").unwrap();
        let attached_b = parse_tag("workkind:two").unwrap();
        let unused_stored = parse_tag("workkind:three").unwrap();
        assert!(db.create_type(&kind).unwrap());
        assert!(db.create_tag(&unused_stored).unwrap());
        db.edit(
            &q_two,
            Some("workkind:one"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();
        db.edit(
            &q_one,
            Some("workkind:two"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();

        let summary = db.plan_delete_types(&[kind.clone()]).unwrap();
        assert_eq!(summary.affected_items, 2);
        assert_eq!(summary.stored_tag_defs, 1);
        assert_eq!(summary.stored_type_defs, 1);

        let result = db.delete_library_types(&[kind.clone()]).unwrap();
        assert!(result.untagged_items >= 2);
        assert_eq!(result.deleted_defs, 2);

        assert!(db.items("workkind:*").unwrap().is_empty());
        assert!(!db.knows_type(&kind));
        assert!(db.find_type_item(&kind).is_none());
        assert!(db.find_tag_item(&attached_a).is_none());
        assert!(db.find_tag_item(&attached_b).is_none());
        assert!(db.find_tag_item(&unused_stored).is_none());
        assert!(db
            .type_entry_page(
                true,
                &TagFilter::parse("workkind"),
                TagCursor::default()
            )
            .entries
            .is_empty());
        assert!(db
            .user_tag_page(&TagFilter::parse("workkind:"), TagCursor::default())
            .entries
            .is_empty());

        for bad in ["size", "name", "rank"] {
            let sys = TagType::from(bad);
            assert!(db.plan_delete_types(&[sys.clone()]).is_err(), "{bad}");
            assert!(db.delete_library_types(&[sys]).is_err(), "{bad}");
        }
    }

    #[test]
    fn untag_items_tags_removes_tags_from_selected_items_and_keeps_defs() {
        let db = Db::with_samples().unwrap();
        let files = db.items("item_kind:file").unwrap();
        assert!(files.len() >= 2);
        let q_two = id_query(&[files[0].id, files[1].id]);

        let tag_a = parse_tag("parttag:alpha").unwrap();
        let tag_b = parse_tag("parttag:beta").unwrap();
        assert!(db.create_tag(&tag_a).unwrap());
        db.edit(
            &q_two,
            Some("parttag:alpha parttag:beta"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();

        assert_eq!(db.untag_items_tags(&[], &[tag_a.clone()]).unwrap(), 0);
        let removed = db
            .untag_items_tags(
                &[files[0].id],
                &[tag_a.clone(), tag_b.clone(), tag_a.clone()],
            )
            .unwrap();
        assert!(removed >= 1);
        assert_eq!(db.items("parttag:alpha").unwrap().len(), 1);
        assert_eq!(db.items("parttag:beta").unwrap().len(), 1);
        assert!(db.find_tag_item(&tag_a).is_some());

        let sys = parse_tag("size:10").unwrap();
        assert!(db.untag_items_tags(&[files[0].id], &[sys]).is_err());
    }

    #[test]
    fn untag_items_types_removes_type_tags_from_selected_items_and_keeps_defs()
    {
        let db = Db::with_samples().unwrap();
        let files = db.items("item_kind:file").unwrap();
        assert!(files.len() >= 2);
        let q_two = id_query(&[files[0].id, files[1].id]);

        let kind = TagType::from("partkind");
        let stored_tag = parse_tag("partkind:stored").unwrap();
        assert!(db.create_type(&kind).unwrap());
        assert!(db.create_tag(&stored_tag).unwrap());
        db.edit(
            &q_two,
            Some("partkind:one partkind:two"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();

        assert_eq!(db.untag_items_types(&[], &[kind.clone()]).unwrap(), 0);
        let removed = db
            .untag_items_types(&[files[0].id], &[kind.clone(), kind.clone()])
            .unwrap();
        assert!(removed >= 1);
        assert_eq!(db.items("partkind:*").unwrap().len(), 1);
        assert!(db.knows_type(&kind));
        assert!(db.find_type_item(&kind).is_some());
        assert!(db.find_tag_item(&stored_tag).is_some());

        let sys = TagType::from("rank");
        assert!(db.untag_items_types(&[files[0].id], &[sys]).is_err());
    }

    #[test]
    fn db_replace_updates_scoped_and_global_tags() {
        let db = Db::with_samples().unwrap();
        let files = db.items("project:selector").unwrap();
        assert!(files.len() >= 2);
        let first = &files[0];
        let second = &files[1];

        let mut no = Answer(false, 0);
        let skipped = db
            .replace("project:selector", "project:renamed", &mut no)
            .unwrap();
        assert_eq!(skipped.updated, 0);
        assert_eq!(no.1, 1);

        let scoped_old =
            format!("item_id:{} & project:selector", first.id.as_i64());
        let mut yes = Answer(true, 0);
        let res = db
            .replace(&scoped_old, "project:scoped_only", &mut yes)
            .unwrap();
        assert!(res.updated >= 1);
        assert_eq!(db.items("project:scoped_only").unwrap().len(), 1);
        assert!(db
            .items("project:selector")
            .unwrap()
            .iter()
            .any(|i| i.id == second.id));
    }

    #[test]
    fn db_edit_rejects_untag_without_tag_query() {
        let db = Db::with_samples().unwrap();
        let mut yes = Answer(true, 0);
        assert!(db
            .edit("name:README.md", None, QueryType::Untag, &mut yes)
            .is_err());
    }

    #[test]
    fn decal_with_options_copies_tags_between_items() {
        let dir = crate::test_support::TempHome::new("db-decal-unit");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();

        let db = Db::with_samples().unwrap();
        let ids = db.register(&[a, b]).unwrap();
        let mut yes = Answer(true, 0);
        let opts = ttfm::edit::WriteOptions::interactive()
            .on_confirm(ttfm::config::ConfirmMode::Never);
        db.edit_with_options(
            &crate::domain::tags::id_query(&[ids[0]]),
            Some("project:copied"),
            QueryType::Tag,
            opts.clone(),
            &mut yes,
        )
        .unwrap();
        db.decal_with_options(
            &crate::domain::tags::id_query(&[ids[0]]),
            "*: - path:",
            &crate::domain::tags::id_query(&[ids[1]]),
            opts,
            &mut yes,
        )
        .unwrap();
        let dst = db
            .items(&crate::domain::tags::id_query(&[ids[1]]))
            .unwrap()
            .pop()
            .unwrap();
        assert!(dst
            .tags
            .entries
            .iter()
            .any(|e| e.typed_tag == ttfm::TypedTag::new("project", "copied")));
    }

    #[test]
    fn db_epoch_increments_on_mutations() {
        let db = Db::with_samples().unwrap();
        let e0 = db.epoch();
        assert_eq!(e0, 0);

        let _ = db.search("*:*", SearchOptions::default()).unwrap();
        assert_eq!(db.epoch(), e0);

        let tag = ttfm::TypedTag::new("epochtest", "one");
        db.create_tag(&tag).unwrap();
        let e1 = db.epoch();
        assert!(e1 > e0);

        db.edit_noconfirm(
            "name:README.md",
            Some("epochtest:one"),
            QueryType::Tag,
        )
        .unwrap();
        assert!(db.epoch() > e1);
    }

    #[test]
    fn unified_type_tag_and_group_pages_order_by_rank_then_name() {
        let db = Db::with_samples().unwrap();
        let filter = TagFilter::default();

        let types = db.all_type_entry_page_with_seed(
            &filter,
            TagCursor::default(),
            None,
        );
        let top3: Vec<String> = types
            .entries
            .iter()
            .take(3)
            .map(|e| e.tag_type.to_string())
            .collect();
        assert_eq!(top3, vec!["album", "project", "status"]);
        assert_eq!(types.entries[3].tag_type, TagType::from("name"));

        let ranked_tag = ttfm::TypedTag::new("status", "zzz_ranked");
        db.create_tag(&ranked_tag).unwrap();
        let tags =
            db.all_tag_page_with_seed(&filter, TagCursor::default(), None);
        assert_eq!(tags.entries.first(), Some(&ranked_tag));

        let proj_ty = TagType::from("project");
        for i in 0..10 {
            let label = format!("p{i:02}");
            db.create_tag(&ttfm::TypedTag::new("project", label.as_str()))
                .unwrap();
        }
        let p1 = db.tags_for_type_page_with_seed(&proj_ty, &filter, 0, 8, None);
        assert_eq!(p1.entries.len(), 8);
        assert!(p1.next.is_some());
        let p2 = db.tags_for_type_page_with_seed(
            &proj_ty,
            &filter,
            p1.next.unwrap().offset,
            8,
            None,
        );
        assert!(!p2.entries.is_empty());
        assert!(p2.next.is_none());

        let filtered = db.tags_for_type_page_with_seed(
            &proj_ty,
            &TagFilter::parse("selector"),
            0,
            8,
            None,
        );
        assert_eq!(
            filtered
                .entries
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>(),
            vec!["project:selector"]
        );

        let low = ttfm::TypedTag::new("project", "p00");
        let high = ttfm::TypedTag::new("project", "p09");
        db.set_tag_ranks(&[(high.clone(), 50_000), (low.clone(), 40_000)])
            .unwrap();
        assert_eq!(db.tag_rank(&high), Some(50_000));
        assert_eq!(db.tag_rank(&low), Some(40_000));
        let reordered =
            db.tags_for_type_page_with_seed(&proj_ty, &filter, 0, 2, None);
        assert_eq!(reordered.entries, vec![high, low]);
    }

    #[test]
    fn all_items_with_order_reuses_page_cache_without_extra_query() {
        let db = Db::shared_samples();
        let order = vec![Order::desc(SType::Rank)];
        let page = db
            .search(
                "*:*",
                SearchOptions {
                    n: Some(PAGE_SIZE),
                    offset: Some(0),
                    order: order.clone(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!page.results.is_empty());

        db.reset_search_query_count();
        let all = db.all_items_with_order("*:*", order).unwrap();
        assert_eq!(db.search_query_count(), 0);
        assert!(all.len() >= page.results.len());
        assert_eq!(&all[..page.results.len()], page.results.as_slice());
    }

    #[test]
    fn find_type_item_and_indexed_dirs_cache_results_until_invalidation() {
        let db = Db::with_samples().unwrap();
        let project = TagType::from("project");
        let status = TagType::from("status");

        db.reset_search_query_count();
        let p1 = db.find_type_item(&project);
        let s1 = db.find_type_item(&status);
        assert!(p1.is_some());
        assert!(s1.is_some());
        assert_eq!(db.search_query_count(), 1);

        let dirs1 = db.indexed_dirs();
        let after_first = db.search_query_count();
        assert!(!dirs1.is_empty());
        let dirs2 = db.indexed_dirs();
        assert_eq!(dirs2, dirs1);
        assert_eq!(db.search_query_count(), after_first);

        let extra_ty = TagType::from("cached_type_test");
        assert!(db.create_type(&extra_ty).unwrap());
        assert!(db.find_type_item(&extra_ty).is_some());
    }

    #[test]
    fn ids_of_batches_multiple_paths_into_single_search_query() {
        let db = Db::shared_samples();
        let paths: Vec<std::path::PathBuf> = db
            .items("item_kind:file")
            .unwrap()
            .into_iter()
            .filter_map(|it| crate::domain::tags::item_path(&it))
            .take(3)
            .collect();
        assert_eq!(paths.len(), 3);

        db.reset_search_query_count();
        let ids = db.ids_of(&paths).unwrap();
        assert_eq!(ids.len(), 3);
        assert_eq!(db.search_query_count(), 1);
    }

    #[test]
    fn delete_library_tags_and_types_batch_multiple_targets() {
        let db = Db::with_samples().unwrap();
        let t1 = ttfm::TypedTag::new("project", "batch_a");
        let t2 = ttfm::TypedTag::new("project", "batch_b");
        let t3 = ttfm::TypedTag::new("project", "batch_c");
        for t in [&t1, &t2, &t3] {
            db.create_tag(t).unwrap();
        }
        db.edit_noconfirm(
            "name:README.md",
            Some("project:batch_a project:batch_b"),
            QueryType::Tag,
        )
        .unwrap();
        db.edit_noconfirm(
            "name:design.md",
            Some("project:batch_c"),
            QueryType::Tag,
        )
        .unwrap();

        db.reset_search_query_count();
        let plan = db
            .plan_delete_tags(&[t1.clone(), t2.clone(), t3.clone()])
            .unwrap();
        assert_eq!(plan.affected_items, 2);
        assert_eq!(plan.stored_tag_defs, 3);
        assert!(
            db.search_query_count() <= 2,
            "plan_delete_tags should batch queries, got {}",
            db.search_query_count()
        );

        db.reset_write_query_count();
        let res = db.delete_library_tags(&[t1, t2, t3]).unwrap();
        assert_eq!(res.untagged_items, 3);
        assert_eq!(res.deleted_defs, 3);
        assert!(
            db.write_query_count() <= 2,
            "delete_library_tags should batch writes, got {}",
            db.write_query_count()
        );

        let ty1 = TagType::from("batch_ty_1");
        let ty2 = TagType::from("batch_ty_2");
        db.create_type(&ty1).unwrap();
        db.create_type(&ty2).unwrap();
        db.create_tag(&ttfm::TypedTag::new("batch_ty_1", "v1"))
            .unwrap();
        db.create_tag(&ttfm::TypedTag::new("batch_ty_2", "v2"))
            .unwrap();
        db.edit_noconfirm(
            "name:README.md",
            Some("batch_ty_1:v1 batch_ty_2:v2"),
            QueryType::Tag,
        )
        .unwrap();

        db.reset_search_query_count();
        let tplan = db.plan_delete_types(&[ty1.clone(), ty2.clone()]).unwrap();
        assert_eq!(tplan.affected_items, 1);
        assert_eq!(tplan.stored_tag_defs, 2);
        assert_eq!(tplan.stored_type_defs, 2);
        assert!(
            db.search_query_count() <= 3,
            "plan_delete_types should batch queries, got {}",
            db.search_query_count()
        );

        db.reset_write_query_count();
        let tres = db.delete_library_types(&[ty1, ty2]).unwrap();
        assert_eq!(tres.untagged_items, 2);
        assert_eq!(tres.deleted_defs, 4);
        assert!(
            db.write_query_count() <= 3,
            "delete_library_types should batch writes, got {}",
            db.write_query_count()
        );
    }

    #[test]
    fn rank_updates_bump_epoch_and_create_tag_avoids_extra_type_scan() {
        let db = Db::with_samples().unwrap();
        let project = TagType::from("project");
        let e0 = db.epoch();
        db.set_type_ranks(&[(project.clone(), 12_500)]).unwrap();
        let e1 = db.epoch();
        assert!(e1 > e0, "set_type_ranks must bump db.epoch()");

        let tag = ttfm::TypedTag::new("project", "epoch_tag");
        db.set_tag_ranks(&[(tag.clone(), 20_000)]).unwrap();
        let e2 = db.epoch();
        assert!(e2 > e1, "set_tag_ranks must bump db.epoch()");

        // Creating a tag under an already-promoted custom type must not run
        // a redundant `type:*` search after cache invalidation.
        let _ = db.find_type_item(&project);
        assert!(
            db.type_rank(&project)
                >= crate::domain::rank_adjust::CREATED_TYPE_RANK
        );
        db.reset_search_query_count();
        let created = ttfm::TypedTag::new("project", "no_extra_type_scan");
        assert!(db.create_tag(&created).unwrap());
        assert_eq!(
            db.search_query_count(),
            0,
            "create_tag on promoted custom type must not rescan type:*"
        );
    }

    #[test]
    fn set_tag_ranks_clears_tag_cache_for_existing_tag_reorder() {
        let db = Db::with_samples().unwrap();
        let alpha = ttfm::TypedTag::new("status", "alpha_cache");
        let beta = ttfm::TypedTag::new("status", "beta_cache");
        db.create_tag(&alpha).unwrap();
        db.create_tag(&beta).unwrap();
        db.set_tag_ranks(&[(alpha.clone(), 10_000), (beta.clone(), 9_000)])
            .unwrap();

        let filter = TagFilter::new("status", "_cache");
        let before =
            db.all_tag_page_with_seed(&filter, TagCursor::default(), None);
        let before_pos_a =
            before.entries.iter().position(|t| t == &alpha).unwrap();
        let before_pos_b =
            before.entries.iter().position(|t| t == &beta).unwrap();
        assert!(before_pos_a < before_pos_b);

        // Both tags already exist in tag_ranks; updating beta must still clear
        // tag_cache so the new rank order is immediately visible.
        db.set_tag_ranks(&[(beta.clone(), 12_000)]).unwrap();
        let after =
            db.all_tag_page_with_seed(&filter, TagCursor::default(), None);
        let after_pos_a =
            after.entries.iter().position(|t| t == &alpha).unwrap();
        let after_pos_b =
            after.entries.iter().position(|t| t == &beta).unwrap();
        assert!(after_pos_b < after_pos_a);
    }
}
