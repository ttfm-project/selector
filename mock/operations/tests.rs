mod decal_tests {
    use super::super::decal::*;
    use super::super::new_item::PROVISIONAL_ITEM_NAME;
    use ttfm::types::{ItemId, ItemKind, Origin, SType};
    use ttfm::{Item, TypedTag};

    fn mk_file_source(id: i64, name: &str, path: &str) -> Item {
        let mut item = Item::new_empty(
            ItemId::Stored(Origin::File.block_lo() + id),
            ItemKind::File,
        );
        item.tags
            .push(TypedTag::new(SType::Path, path), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Name, name), Origin::File);
        item.tags
            .push(TypedTag::new("project", "alpha"), Origin::User);
        item.tags
            .push(TypedTag::new("project", "beta"), Origin::User);
        item.tags
            .push(TypedTag::new("status", "todo"), Origin::User);
        item
    }

    #[test]
    fn collect_decal_entries_partitions_normal_filelink_and_name() {
        let src = mk_file_source(1, "cat.png", "/tmp/cat.png");
        let entries = collect_decal_entries(&[src], &[ItemId::Stored(99)]);
        assert_eq!(entries.len(), 5);
        assert!(!entries[0].is_special);
        assert!(!entries[1].is_special);
        assert!(!entries[2].is_special);
        assert!(matches!(entries[3].kind, DecalEntryKind::FileLink { .. }));
        assert!(entries[3].is_special);
        assert!(!entries[3].explicit_only);
        assert!(matches!(entries[4].kind, DecalEntryKind::Name(_)));
        assert!(entries[4].explicit_only);
    }

    #[test]
    fn collect_decal_entries_skips_provisional_name_and_self_filelink() {
        let mut src = mk_file_source(2, PROVISIONAL_ITEM_NAME, "/tmp/tmp.txt");
        let self_id = src.id;
        src.tags
            .push(TypedTag::new(SType::Size, 123_i64), Origin::Builtin);
        let entries = collect_decal_entries(&[src], &[self_id]);
        assert!(!entries
            .iter()
            .any(|e| matches!(e.kind, DecalEntryKind::Name(_))));
        assert!(!entries
            .iter()
            .any(|e| matches!(e.kind, DecalEntryKind::FileLink { .. })));
        assert!(!entries.iter().any(|e| e.display.starts_with("size:")));
    }

    #[test]
    fn type_query_round_trips_every_selection_pattern() {
        let src = mk_file_source(3, "a.txt", "/tmp/a.txt");
        let entries = collect_decal_entries(&[src], &[ItemId::Stored(99)]);
        assert_eq!(entries.len(), 5);
        for mask in 0..(1_usize << entries.len()) {
            let selected: Vec<bool> =
                (0..entries.len()).map(|i| (mask & (1 << i)) != 0).collect();
            let q = build_type_query_from_selection(&entries, &selected);
            if mask == 0 {
                assert!(q.is_empty());
                continue;
            }
            let parsed = parse_type_query(&q)
                .unwrap_or_else(|err| panic!("failed to parse {q:?}: {err}"));
            let actual: Vec<bool> =
                entries.iter().map(|e| parsed.matches_entry(e)).collect();
            assert_eq!(actual, selected, "mask={mask} query={q:?}");
        }
        assert_eq!(
            build_type_query_from_selection(
                &entries,
                &[false, false, true, false, false],
            ),
            "status:"
        );
        assert_eq!(
            build_type_query_from_selection(
                &entries,
                &[true, false, false, false, false],
            ),
            "project:alpha"
        );
        assert_eq!(
            build_type_query_from_selection(
                &entries,
                &[true, false, true, false, false],
            ),
            "project:alpha | status:"
        );
        assert_eq!(
            build_type_query_from_selection(
                &entries,
                &[false, true, true, true, false],
            ),
            "*: - project:alpha"
        );
    }

    #[test]
    fn parse_type_query_handles_quotes_wildcards_and_errors() {
        let q = parse_type_query("*: - (project:\"foo bar\" | path:)").unwrap();
        let spaced = DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("project", "foo bar")),
            display: "project:foo bar".into(),
            explicit_only: false,
            is_special: false,
        };
        let other = DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("project", "baz")),
            display: "project:baz".into(),
            explicit_only: false,
            is_special: false,
        };
        assert!(!q.matches_entry(&spaced));
        assert!(q.matches_entry(&other));

        let star = parse_type_query("*:").unwrap();
        let name = DecalEntry {
            kind: DecalEntryKind::Name(TypedTag::new(SType::Name, "a.txt")),
            display: "name:a.txt".into(),
            explicit_only: true,
            is_special: true,
        };
        assert!(!star.matches_entry(&name));
        assert!(parse_type_query("name:").unwrap().matches_entry(&name));
        assert!(parse_type_query("").is_err());
        assert!(parse_type_query("*: - (").is_err());
        assert!(parse_type_query("project").is_err());
    }

    #[test]
    fn type_query_round_trips_hyphen_space_quote_and_glob_labels() {
        let entries = vec![
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("project", "foo-bar")),
                display: "project:foo-bar".into(),
                explicit_only: false,
                is_special: false,
            },
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("due", "2026-12-27")),
                display: "due:2026-12-27".into(),
                explicit_only: false,
                is_special: false,
            },
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new(
                    "memo",
                    "say \"hi\" *",
                )),
                display: "memo:say \"hi\" *".into(),
                explicit_only: false,
                is_special: false,
            },
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("project", "a[1]")),
                display: "project:a[1]".into(),
                explicit_only: false,
                is_special: false,
            },
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("project", "a1")),
                display: "project:a1".into(),
                explicit_only: false,
                is_special: false,
            },
        ];
        for i in 0..entries.len() {
            let mut selected = vec![false; entries.len()];
            selected[i] = true;
            let q = build_type_query_from_selection(&entries, &selected);
            let parsed = parse_type_query(&q)
                .unwrap_or_else(|err| panic!("failed to parse {q:?}: {err}"));
            let actual: Vec<bool> =
                entries.iter().map(|e| parsed.matches_entry(e)).collect();
            assert_eq!(actual, selected, "entry={i} query={q:?}");
        }
    }

    #[test]
    fn type_query_round_trips_backslash_and_control_escapes() {
        let tricky = [
            "dir\\file",
            "line1\nline2",
            "col1\tcol2",
            "cr\rtext",
            "a\\\"b*?[c]\n\t\\d",
        ];
        let entries: Vec<DecalEntry> = tricky
            .iter()
            .map(|label| DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("note", *label)),
                display: (*label).into(),
                explicit_only: false,
                is_special: false,
            })
            .collect();
        for i in 0..entries.len() {
            let mut selected = vec![false; entries.len()];
            selected[i] = true;
            let q = build_type_query_from_selection(&entries, &selected);
            let parsed = parse_type_query(&q)
                .unwrap_or_else(|err| panic!("failed to parse {q:?}: {err}"));
            let actual: Vec<bool> =
                entries.iter().map(|e| parsed.matches_entry(e)).collect();
            assert_eq!(actual, selected, "entry={i} query={q:?}");
        }
    }
}

mod new_item_tests {
    use super::super::new_item::PROVISIONAL_ITEM_NAME;
    use super::super::new_item::*;
    use super::super::templates::OsTemplate;
    use std::path::PathBuf;
    use ttfm::types::SType;
    use ttfm::{TagType, TypedTag};

    fn sample_tpl() -> OsTemplate {
        OsTemplate {
            display_name: "My Note.md".into(),
            filename: "My Note.md".into(),
            path: PathBuf::from("/tmp/tpl/My \"Note\".md"),
        }
    }

    #[test]
    fn plan_creation_branches_handles_or_parentdir_tags_and_hints() {
        let q = "parentdir:\"/tmp/a\" & stem:report & extension:md & \
             project:alpha | parentdir:\"/tmp/b\" & mood:calm";
        let branches = plan_creation_branches(q).unwrap();
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[0].parentdir, Some(PathBuf::from("/tmp/a")));
        assert_eq!(branches[0].default_name.as_deref(), Some("report.md"));
        assert_eq!(branches[0].tags, vec![TypedTag::new("project", "alpha")]);
        assert!(branches[0].uncreatable_reason.is_none());

        assert_eq!(branches[1].parentdir, Some(PathBuf::from("/tmp/b")));
        assert_eq!(branches[1].tags, vec![TypedTag::new("mood", "calm")]);
    }

    #[test]
    fn plan_creation_branches_rejects_conflicting_and_meta_queries() {
        let conflict = plan_creation_branches(
            "parentdir:\"/tmp/a\" & parentdir:\"/tmp/b\"",
        )
        .unwrap();
        assert!(conflict[0].uncreatable_reason.is_some());

        let combo =
            plan_creation_branches("parentdir:\"/tmp/a\" & itemfile_type:text")
                .unwrap();
        assert!(combo[0].uncreatable_reason.is_some());

        let agg = plan_creation_branches("count(project:a)").unwrap();
        assert!(agg[0].uncreatable_reason.is_some());

        let wildcard = plan_creation_branches("parentdir:\"/tmp/*\"").unwrap();
        assert!(wildcard[0].uncreatable_reason.is_some());
    }

    #[test]
    fn build_create_spec_escapes_quotes_and_uses_provisional_name_for_blank() {
        let mut branch = CreationBranch::default();
        branch.tags.push(TypedTag::new("project", "alpha"));
        let item_plan = build_create_spec(&branch, &CreateChoice::Item, "   ");
        assert_eq!(
            item_plan,
            CreateExecPlan::Single {
                search: "new::".into(),
                edit: Some(format!(
                    "name:\"{PROVISIONAL_ITEM_NAME}\" rank:{} project:alpha",
                    crate::domain::rank_adjust::CREATED_ITEM_RANK
                )),
            }
        );

        let mut dir_branch = CreationBranch::default();
        dir_branch.parentdir = Some(PathBuf::from("/tmp/my dir"));
        dir_branch.tags = vec![TypedTag::new("project", "beta")];
        let tpl = sample_tpl();
        let moved = build_create_spec(
            &dir_branch,
            &CreateChoice::Template(tpl),
            "out \"1\".md",
        );
        match moved {
            CreateExecPlan::TemplateIntoDir {
                temp_edit,
                target_path,
            } => {
                assert!(temp_edit
                    .contains("itemdata:::\"/tmp/tpl/My \\\"Note\\\".md\""));
                assert!(temp_edit.contains("name:\"out \\\"1\\\".md\""));
                assert!(temp_edit.contains("project:beta"));
                assert_eq!(
                    target_path,
                    PathBuf::from("/tmp/my dir/out \"1\".md")
                );
            }
            other => panic!("expected TemplateIntoDir, got {other:?}"),
        }
    }

    #[test]
    fn itemfile_type_without_parentdir_omits_new_item_option() {
        let branches = plan_creation_branches("itemfile_type:gztext").unwrap();
        let menu = creation_menu_items(&branches, &[sample_tpl()]);
        let labels: Vec<&str> = menu.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["テキストファイル", "My Note.md"]);
    }

    #[test]
    fn itemdata_without_parentdir_omits_templates() {
        let branches = plan_creation_branches("itemdata:hello").unwrap();
        let menu = creation_menu_items(&branches, &[sample_tpl()]);
        let labels: Vec<&str> = menu.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["テキストファイル"]);
    }

    #[test]
    fn parse_tag_or_type_input_splits_type_and_tag_by_colon() {
        assert_eq!(
            parse_tag_or_type_input("Mood", TagOrTypeMode::Either),
            Ok(ParsedTagOrType::Type(TagType::from("mood")))
        );
        assert_eq!(
            parse_tag_or_type_input("mood:", TagOrTypeMode::Either),
            Ok(ParsedTagOrType::Type(TagType::from("mood")))
        );
        assert_eq!(
            parse_tag_or_type_input("Project:alpha", TagOrTypeMode::Either),
            Ok(ParsedTagOrType::Tag(TypedTag::new("project", "alpha")))
        );
        assert!(
            parse_tag_or_type_input("mood", TagOrTypeMode::TagOnly).is_err()
        );
        assert!(
            parse_tag_or_type_input("mood:calm", TagOrTypeMode::TypeOnly)
                .is_err()
        );
        assert!(parse_tag_or_type_input("   ", TagOrTypeMode::Either).is_err());
        assert!(parse_tag_or_type_input("size", TagOrTypeMode::Either).is_err());
        assert!(
            parse_tag_or_type_input("size:10", TagOrTypeMode::Either).is_err()
        );
    }

    #[test]
    fn filter_create_type_candidates_stops_after_colon_and_sorts_prefixes() {
        let all = vec![
            "status".to_string(),
            "alpha_project".to_string(),
            "project".to_string(),
            "Project".to_string(),
            "priority".to_string(),
        ];
        assert_eq!(
            filter_create_type_candidates(&all, "pr"),
            vec!["priority", "project", "alpha_project"]
        );
        assert_eq!(
            filter_create_type_candidates(&all, "pro"),
            vec!["project", "alpha_project"]
        );
        assert!(filter_create_type_candidates(&all, "project:").is_empty());
        assert!(filter_create_type_candidates(&all, "project:a").is_empty());
    }

    #[test]
    fn file_def_and_system_constraints_narrow_capabilities() {
        let tpl_md = sample_tpl();
        let tpl_png = OsTemplate {
            display_name: "Blank.png".into(),
            filename: "Blank.png".into(),
            path: PathBuf::from("/tmp/tpl/Blank.png"),
        };
        let tpls = [tpl_md, tpl_png];

        let path_ok =
            plan_creation_branches("path:\"/tmp/d/note.md\"").unwrap();
        assert_eq!(path_ok[0].parentdir, Some(PathBuf::from("/tmp/d")));
        assert_eq!(path_ok[0].default_name.as_deref(), Some("note.md"));
        assert!(!path_ok[0].allow_item);
        assert!(!path_ok[0].allow_tag_def);
        assert!(!path_ok[0].allow_type_def);
        assert!(path_ok[0].allow_text_file);

        let ext = plan_creation_branches("extension:md").unwrap();
        assert_eq!(
            creation_menu_items(&ext, &tpls)
                .iter()
                .map(|m| m.label.as_str())
                .collect::<Vec<_>>(),
            vec!["テキストファイル", "My Note.md"]
        );

        let is_file = plan_creation_branches("is_dir:false").unwrap();
        assert!(!is_file[0].allow_item);
        assert!(is_file[0].allow_text_file);
        assert!(!is_file[0].allow_tag_def);

        let origin_file = plan_creation_branches("origin:file").unwrap();
        assert!(!origin_file[0].allow_item);
        assert!(origin_file[0].allow_text_file);

        for bad in [
            "path:\"relative/a.txt\"",
            "path:\"/tmp/*\"",
            "origin:builtin",
            "origin:plugin",
            "size:10",
            "hash:abc",
            "filelink:1",
            "definition:foo",
            "item_kind:unknown",
            "tag:size:10",
            "type:size",
            "tag:* & type:*",
            "mtime:1700000000 & tag:*",
            "itemfile:\"/tmp/a\" & item_kind:item",
        ] {
            let branches = plan_creation_branches(bad).unwrap();
            assert!(
                creation_menu_items(&branches, &tpls).is_empty(),
                "{bad} must be uncreatable"
            );
        }

        let concrete_tag =
            plan_creation_branches("tag:\"project:demo\"").unwrap();
        assert_eq!(
            concrete_tag[0].default_name.as_deref(),
            Some("project:demo")
        );
        assert_eq!(tag_or_type_mode_for(&concrete_tag), TagOrTypeMode::TagOnly);

        let concrete_type = plan_creation_branches("type:mood").unwrap();
        assert_eq!(concrete_type[0].default_name.as_deref(), Some("mood"));
        assert_eq!(
            tag_or_type_mode_for(&concrete_type),
            TagOrTypeMode::TypeOnly
        );
    }

    #[test]
    fn header_and_unwritable_notice_reflect_branches() {
        let mut single =
            plan_creation_branches("parentdir:\"/tmp/x\"").unwrap();
        assert_eq!(creation_menu_header(&single), "+新規作成 (/tmp/x)");
        assert_eq!(unwritable_file_notice(&single), None);

        validate_branch_dirs(&mut single, |_| Err("書き込み権限がありません"));
        assert_eq!(
            unwritable_file_notice(&single).as_deref(),
            Some("書き込み権限がありません")
        );
        assert!(creation_menu_items(&single, &[]).is_empty());

        let multi = plan_creation_branches(
            "parentdir:\"/tmp/a\" | parentdir:\"/tmp/b\"",
        )
        .unwrap();
        assert_eq!(creation_menu_header(&multi), "+新規作成");

        let mut dir_ok =
            crate::test_support::TempHome::new("new-item-writable");
        assert!(check_dir_writable(&dir_ok).is_ok());
        let missing = dir_ok.join("nope");
        assert_eq!(
            check_dir_writable(&missing),
            Err("ディレクトリが存在しません")
        );
        let _ = &mut dir_ok;
    }

    #[test]
    fn tag_or_type_inherits_name_constraint_without_affecting_item() {
        let branches = plan_creation_branches("name:Label & tag:*").unwrap();
        let def_tags = def_inherited_tags(&branches[0]);
        assert!(def_tags.contains(&TypedTag::new(SType::Name, "Label")));
        assert!(!branches[0]
            .tags
            .contains(&TypedTag::new(SType::Name, "Label")));
    }

    #[test]
    fn validate_creation_filename_rejects_traversal_and_separators() {
        assert!(validate_creation_filename("memo.md").is_ok());
        assert!(validate_creation_filename("").is_ok());
        assert!(validate_creation_filename("../evil.txt").is_err());
        assert!(validate_creation_filename("sub/file.txt").is_err());
        assert!(validate_creation_filename("/abs/file.txt").is_err());
        assert!(validate_creation_filename("..").is_err());
        assert!(validate_creation_filename(".").is_err());
    }
}

mod decal_dialog_tests {
    use relm4::gtk;
    use relm4::gtk::prelude::*;
    use ttfm::types::{ItemId, SType};
    use ttfm::TypedTag;

    use super::super::decal_dialog::decal::{
        build_decal_modal_form, format_group_label, group_decal_entries,
    };
    use super::super::decal_dialog::DecalSide;
    use crate::kit::overlay::Modal;
    use crate::operations::decal::{DecalEntry, DecalEntryKind};

    #[test]
    fn group_decal_entries_and_labels_group_by_type_and_format_counts() {
        let entries = vec![
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("project", "a")),
                display: "project:a".into(),
                explicit_only: false,
                is_special: false,
            },
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("project", "b")),
                display: "project:b".into(),
                explicit_only: false,
                is_special: false,
            },
            DecalEntry {
                kind: DecalEntryKind::FileLink {
                    source_id: ItemId::Stored(1),
                    display: "cat.png".into(),
                    source_type: SType::Path,
                    source_path: "/tmp/cat.png".into(),
                },
                display: "filelink:cat.png (TypeQuery: path:)".into(),
                explicit_only: false,
                is_special: true,
            },
            DecalEntry {
                kind: DecalEntryKind::FileLink {
                    source_id: ItemId::Stored(2),
                    display: "note.md".into(),
                    source_type: SType::Itemfile,
                    source_path: "/tmp/note.md".into(),
                },
                display: "filelink:note.md (TypeQuery: itemfile:)".into(),
                explicit_only: false,
                is_special: true,
            },
            DecalEntry {
                kind: DecalEntryKind::Name(TypedTag::new(SType::Name, "cat")),
                display: "name:cat (明示指定時のみ)".into(),
                explicit_only: true,
                is_special: true,
            },
        ];
        let groups = group_decal_entries(&entries);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].key, "project");
        assert_eq!(groups[0].entry_indices, vec![0, 1]);
        assert!(!groups[0].is_special);
        assert_eq!(groups[1].key, "filelink");
        assert_eq!(groups[1].base_label, "filelink:");
        assert_eq!(groups[1].entry_indices, vec![2, 3]);
        assert!(groups[1].is_special);
        assert_eq!(groups[2].key, "name");
        assert_eq!(groups[2].base_label, "name:");
        assert!(groups[2].is_special);

        assert_eq!(format_group_label("status:", 1, 1), "status:");
        assert_eq!(format_group_label("project:", 2, 2), "project: (2)");
        assert_eq!(format_group_label("project:", 0, 2), "project: (2)");
        assert_eq!(format_group_label("project:", 1, 2), "project: (1/2)");
    }

    #[test]
    fn decal_modal_handles_only_explicit_name_entry_initially_disabled() {
        crate::on_gtk_thread(|| {
            let entries = vec![DecalEntry {
                kind: DecalEntryKind::Name(TypedTag::new(SType::Name, "a.txt")),
                display: "name:a.txt (明示指定時のみ)".into(),
                explicit_only: true,
                is_special: true,
            }];
            let overlay = gtk::Overlay::new();
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let modal = Modal::new(&overlay, &header);
            let from =
                DecalSide::single_icon("a.txt", "text-x-generic-symbolic");
            let to = DecalSide::single_icon("b.txt", "text-x-generic-symbolic");
            let form = build_decal_modal_form(&from, &to, &entries, &modal);
            assert!(!form.is_submittable());
            assert!(form.effective_query().is_err());

            let all = crate::widget_descendants(form.root.upcast_ref());
            assert!(!all
                .iter()
                .any(|w| w.widget_name() == "decal-special-sep"));
            let select_all = all
                .iter()
                .find(|w| w.widget_name() == "decal-select-all")
                .cloned()
                .unwrap();
            assert!(!select_all.is_sensitive());
            let btn = all
                .into_iter()
                .find(|w| w.widget_name() == "decal-tag-btn-0")
                .and_then(|w| w.downcast::<gtk::ToggleButton>().ok())
                .unwrap();
            assert!(!btn.is_active());
            btn.set_active(true);
            assert!(form.is_submittable());
            assert_eq!(form.effective_query().unwrap(), "name:");
            let weak_root = form.root.downgrade();
            drop(btn);
            drop(select_all);
            drop(form);
            assert!(
                weak_root.upgrade().is_none(),
                "DecalDialogForm must not retain strong reference cycles"
            );
        });
    }

    #[test]
    fn decal_modal_always_iconizes_short_file_id_labels_and_mini_card() {
        crate::on_gtk_thread(|| {
            let entries = vec![DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("file_id", "abc")),
                display: "file_id:abc".into(),
                explicit_only: false,
                is_special: false,
            }];
            let overlay = gtk::Overlay::new();
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let modal = Modal::new(&overlay, &header);
            let from = DecalSide::single_icon(
                "file_id:deadbeef",
                "text-x-generic-symbolic",
            );
            let to = DecalSide::single_icon("b.txt", "text-x-generic-symbolic");
            let form = build_decal_modal_form(&from, &to, &entries, &modal);
            let all = crate::widget_descendants(form.root.upcast_ref());
            let tag_btn = all
                .iter()
                .find(|w| w.widget_name() == "decal-tag-btn-0")
                .expect("file_id tag toggle");
            let tag_desc = crate::widget_descendants(tag_btn);
            assert!(tag_desc
                .iter()
                .any(|w| w.has_css_class("label-identicon")));
            assert!(tag_desc
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .any(|l| l.text() == "file_id:"));
            assert!(!tag_desc
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .any(|l| l.text().contains("abc")));

            let dir_cards = all
                .iter()
                .find(|w| w.widget_name() == "decal-direction-cards")
                .expect("direction cards");
            let card_desc = crate::widget_descendants(dir_cards);
            assert!(card_desc
                .iter()
                .any(|w| w.has_css_class("label-identicon")));
            assert!(!card_desc
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .any(|l| l.text().contains("deadbeef")));
        });
    }

    #[test]
    fn dir_drop_modal_form_has_no_strong_reference_cycle() {
        use std::path::PathBuf;

        use super::super::decal_dialog::dir_drop::build_dir_drop_modal_form;
        use crate::operations::dir_drop::DirDropAnalysis;

        crate::on_gtk_thread(|| {
            let make_sides = || {
                (
                    DecalSide::single_icon("a.txt", "text-x-generic-symbolic"),
                    DecalSide::single_icon("dir", "folder-symbolic"),
                )
            };
            let analysis = DirDropAnalysis {
                dest_dir: PathBuf::from("/tmp/dest"),
                move_relocate_ids: vec![ItemId::Stored(1)],
                move_itemfile_targets: Vec::new(),
                move_abstract_item_ids: Vec::new(),
                copy_source_ids: vec![ItemId::Stored(1)],
                skipped_non_file_count: 0,
            };
            let entries = vec![DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("project", "a")),
                display: "project:a".into(),
                explicit_only: false,
                is_special: false,
            }];

            for decal_entries in [&entries[..], &[]] {
                let overlay = gtk::Overlay::new();
                let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                let modal = Modal::new(&overlay, &header);
                let env = crate::operations::path_card::MockPathEnv::new(
                    &["/tmp/src/a.txt"],
                    &["/", "/tmp", "/tmp/src", "/tmp/dest"],
                    &[],
                    &[],
                    &["/", "/tmp/"],
                );
                let path_req = crate::operations::path_card::PathCardRequest {
                    op: crate::operations::path_card::OpKind::Move,
                    show_back: true,
                    initial_focus:
                        crate::operations::path_card::InitialFocus::Confirm,
                    sources: vec![
                        crate::operations::path_card::PathSourceItem {
                            item_id: ItemId::Stored(1),
                            from_path: "/tmp/src/a.txt".into(),
                            is_itemfile: false,
                            is_hardlink_entry: false,
                            is_dir: false,
                            is_abstract_item: false,
                            display_name: None,
                            default_filename: None,
                            default_to_path: Some("/tmp/dest/a.txt".into()),
                        },
                    ],
                    dest_dir: Some(PathBuf::from("/tmp/dest")),
                    relocate_tags: Vec::new(),
                    skipped_non_file: 0,
                    env,
                    on_refresh: None,
                };
                let form = build_dir_drop_modal_form(
                    make_sides,
                    &analysis,
                    decal_entries,
                    path_req,
                    (None, None),
                    &modal,
                );
                let weak_root = form.root.downgrade();
                let weak_modal_backdrop = modal.downgrade();
                drop(form);
                drop(modal);
                drop(overlay);
                assert!(
                    weak_root.upgrade().is_none(),
                    "DirDropModalForm must not retain strong reference cycles"
                );
                assert!(
                    weak_modal_backdrop.upgrade().is_none(),
                    "Modal must not retain strong reference cycles after dir drop"
                );
            }
        });
    }
}
