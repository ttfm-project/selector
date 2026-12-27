use super::*;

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
    let conflict =
        plan_creation_branches("parentdir:\"/tmp/a\" & parentdir:\"/tmp/b\"")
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
                "name:\"{PROVISIONAL_ITEM_NAME}\" rank:1 project:alpha"
            )),
        }
    );

    let dir_branch = CreationBranch {
        parentdir: Some(PathBuf::from("/tmp/my dir")),
        tags: vec![TypedTag::new("project", "beta")],
        ..Default::default()
    };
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
            assert_eq!(target_path, PathBuf::from("/tmp/my dir/out \"1\".md"));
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
    assert!(parse_tag_or_type_input("mood", TagOrTypeMode::TagOnly).is_err());
    assert!(
        parse_tag_or_type_input("mood:calm", TagOrTypeMode::TypeOnly).is_err()
    );
    assert!(parse_tag_or_type_input("   ", TagOrTypeMode::Either).is_err());
    assert!(parse_tag_or_type_input("size", TagOrTypeMode::Either).is_err());
    assert!(parse_tag_or_type_input("size:10", TagOrTypeMode::Either).is_err());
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

    let path_ok = plan_creation_branches("path:\"/tmp/d/note.md\"").unwrap();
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

    let concrete_tag = plan_creation_branches("tag:\"project:demo\"").unwrap();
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
    let mut single = plan_creation_branches("parentdir:\"/tmp/x\"").unwrap();
    assert_eq!(creation_menu_header(&single), "+新規作成 (/tmp/x)");
    assert_eq!(unwritable_file_notice(&single), None);

    validate_branch_dirs(&mut single, |_| Err("書き込み権限がありません"));
    assert_eq!(
        unwritable_file_notice(&single).as_deref(),
        Some("書き込み権限がありません")
    );
    assert!(creation_menu_items(&single, &[]).is_empty());

    let multi =
        plan_creation_branches("parentdir:\"/tmp/a\" | parentdir:\"/tmp/b\"")
            .unwrap();
    assert_eq!(creation_menu_header(&multi), "+新規作成");

    let mut dir_ok = crate::test_support::TempHome::new("new-item-writable");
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
