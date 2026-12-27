use super::{
    analyze_query_chips, remove_and_tag, remove_and_type, remove_diff_tag,
    remove_diff_type, remove_func_tag, remove_func_type, remove_nest_type,
    remove_or_tag, remove_or_type, ChipQueryRole, QueryFunc, STAR_QUERY,
};
use crate::model::query::join_all_or;
use crate::model::tags::parse_tag;
use ttfm::TagType;

#[test]
fn analyze_query_chips_classifies_or_and_not_tags_and_types() {
    let a = parse_tag("project:selector").unwrap();
    let b = parse_tag("status:todo").unwrap();
    let c = parse_tag("status:done").unwrap();
    let t_proj = TagType::from("project");
    let t_status = TagType::from("status");

    assert_eq!(analyze_query_chips(STAR_QUERY), Default::default());
    assert_eq!(analyze_query_chips(""), Default::default());
    assert_eq!(analyze_query_chips("project: |"), Default::default());

    let single = analyze_query_chips("project:selector");
    assert_eq!(single.or_tags, vec![a.clone()]);
    assert_eq!(single.tag_role(&a), Some(ChipQueryRole::Or));
    assert_eq!(single.tag_role(&b), None);

    let or_q = analyze_query_chips("project:selector | status:todo");
    assert_eq!(or_q.or_tags, vec![a.clone(), b.clone()]);
    assert!(or_q.and_tags.is_empty());

    let and_q = analyze_query_chips("project:selector & status:todo");
    assert!(and_q.or_tags.is_empty());
    assert_eq!(and_q.and_tags, vec![a.clone(), b.clone()]);

    let diff_q =
        analyze_query_chips("(project:selector | status:todo) - status:done");
    assert_eq!(diff_q.or_tags, vec![a.clone(), b.clone()]);
    assert_eq!(diff_q.not_tags, vec![c.clone()]);

    let ne_q = analyze_query_chips("status: :^= todo");
    assert_eq!(ne_q.not_tags, vec![b.clone()]);
    assert_eq!(ne_q.tag_role(&b), Some(ChipQueryRole::Not));

    let proj_colon = analyze_query_chips("project:");
    assert_eq!(proj_colon.or_types, vec![t_proj.clone()]);
    let proj_star = analyze_query_chips("project:*");
    assert_eq!(proj_star.or_types, vec![t_proj.clone()]);

    let type_or = analyze_query_chips("project: | status:");
    assert_eq!(type_or.or_types, vec![t_proj.clone(), t_status.clone()]);

    let mixed = analyze_query_chips("project: & status:todo");
    assert_eq!(mixed.and_types, vec![t_proj.clone()]);
    assert_eq!(mixed.and_tags, vec![b.clone()]);

    let type_diff = analyze_query_chips("project:* - status:*");
    assert_eq!(type_diff.or_types, vec![t_proj.clone()]);
    assert_eq!(type_diff.not_types, vec![t_status]);

    let and_diff =
        analyze_query_chips("(project:selector & status:todo) - status:done");
    assert!(and_diff.or_tags.is_empty());
    assert_eq!(and_diff.and_tags, vec![a.clone(), b.clone()]);
    assert_eq!(and_diff.not_tags, vec![c]);

    let priority = analyze_query_chips(
        "(project:selector | status:todo) - project:selector",
    );
    assert_eq!(priority.tag_role(&a), Some(ChipQueryRole::Or));

    let t_ext = TagType::from("extension");
    let t_size = TagType::from("size");
    let nest_tag = analyze_query_chips("project: &: (status:todo)");
    assert_eq!(nest_tag.nest_types, vec![t_proj.clone()]);
    assert_eq!(nest_tag.or_tags, vec![b.clone()]);
    assert_eq!(nest_tag.type_role(&t_proj), Some(ChipQueryRole::Nest));
    assert!(nest_tag.has_non_or());

    let nest_chain =
        analyze_query_chips("project: &: extension: &: sum(size:)");
    assert_eq!(nest_chain.nest_types, vec![t_proj.clone(), t_ext.clone()]);
    assert_eq!(nest_chain.type_role(&t_proj), Some(ChipQueryRole::Nest));
    assert_eq!(nest_chain.type_role(&t_ext), Some(ChipQueryRole::Nest));
    assert_eq!(nest_chain.type_role(&t_size), None);
}

#[test]
fn query_chip_states_tracks_active_and_non_or() {
    assert!(!analyze_query_chips(STAR_QUERY).active);
    assert!(!analyze_query_chips("").active);
    assert!(!analyze_query_chips("project: |").active);

    let only_or = analyze_query_chips("project:selector | status:todo");
    assert!(only_or.active);
    assert!(!only_or.has_non_or());

    let with_and = analyze_query_chips("project:selector & status:todo");
    assert!(with_and.active);
    assert!(with_and.has_non_or());

    let with_not = analyze_query_chips("project:selector - status:todo");
    assert!(with_not.active);
    assert!(with_not.has_non_or());
}

#[test]
fn join_all_or_appends_pipe_branches() {
    let one = vec!["a:1".to_string()];
    let two = vec!["b:2".to_string(), "c:3".to_string()];
    assert_eq!(join_all_or(STAR_QUERY, &one), "a:1");
    assert_eq!(join_all_or("", &one), "a:1");
    assert_eq!(join_all_or("a:1", &[]), "a:1");
    assert_eq!(join_all_or("a:1", &two), "a:1 | b:2 | c:3");
    assert_eq!(
        join_all_or("a:1 & b:2", &[String::from("c:3")]),
        "a:1 & b:2 | c:3"
    );
}

#[test]
fn remove_or_tag_removes_only_top_level_or_branches() {
    let a = parse_tag("a:1").unwrap();
    let c = parse_tag("c:3").unwrap();
    let todo = parse_tag("status:todo").unwrap();

    assert_eq!(remove_or_tag("a:1", &a), STAR_QUERY);
    assert_eq!(remove_or_tag("a:1 | b:2", &a), "b:2");
    assert_eq!(remove_or_tag("a:1 & b:2 | c:3", &c), "a:1 & b:2");
    assert_eq!(
        remove_or_tag("a:1 & b:2 | c:3 | d:4", &c),
        "a:1 & b:2 | d:4"
    );
    assert_eq!(remove_or_tag("a:1 & b:2", &a), "a:1 & b:2");
    assert_eq!(remove_or_tag("(a:1 | b:2) & c:3", &a), "(a:1 | b:2) & c:3");
    assert_eq!(remove_or_tag("(a:1 | b:2) - c:3", &a), "b:2 - c:3");
    assert_eq!(remove_or_tag("a:1 - b:2", &a), "*:* - b:2");
    assert_eq!(remove_or_tag("(a:1 | b:2) - a:1", &a), "b:2 - a:1");
    assert_eq!(remove_or_tag("a:1 - b:2 | c:3", &c), "a:1 - b:2");
    assert_eq!(remove_or_tag("a:1 | b:2 | a:1", &a), "b:2");
    assert_eq!(
        remove_or_tag("project: &: (status:todo | a:1)", &todo),
        "project: &: a:1"
    );
}

#[test]
fn remove_or_type_removes_only_top_level_or_types() {
    let proj = TagType::from("project");
    let prio = TagType::from("priority");

    assert_eq!(remove_or_type("project:", &proj), STAR_QUERY);
    assert_eq!(remove_or_type("project: | status:", &proj), "status:");
    assert_eq!(
        remove_or_type("project: & status:todo | priority:", &prio),
        "project: & status:todo"
    );
    assert_eq!(
        remove_or_type("project:* - status:*", &proj),
        "*:* - status:*"
    );
}

#[test]
fn remove_and_diff_and_nest_remove_matching_operands() {
    let a = parse_tag("a:1").unwrap();
    let b = parse_tag("b:2").unwrap();
    let c = parse_tag("c:3").unwrap();
    let proj = TagType::from("project");
    let ext = TagType::from("extension");
    let status = TagType::from("status");

    assert_eq!(remove_and_tag("a:1 & b:2", &a), "b:2");
    assert_eq!(remove_and_tag("a:1 & b:2", &b), "a:1");
    assert_eq!(remove_and_tag("a:1 & b:2 & c:3", &b), "a:1 & c:3");
    assert_eq!(remove_and_tag("(a:1 | b:2) & c:3", &c), "(a:1 | b:2)");
    assert_eq!(remove_and_tag("a:1 & b:2 | c:3", &a), "b:2 | c:3");
    assert_eq!(remove_and_type("project: & status:", &proj), "status:");

    assert_eq!(remove_diff_tag("a:1 - b:2", &b), "a:1");
    assert_eq!(remove_diff_tag("*:* - b:2", &b), STAR_QUERY);
    assert_eq!(remove_diff_tag("a:1 - b:2 - c:3", &b), "a:1 - c:3");
    assert_eq!(remove_diff_tag("a:1 - (b:2 | c:3)", &b), "a:1 - c:3");
    assert_eq!(remove_diff_type("project: -: status:", &status), "project:");

    assert_eq!(
        remove_nest_type("project: &: status:todo", &proj),
        "status:todo"
    );
    assert_eq!(
        remove_nest_type("project: &: extension: &: sum(size:)", &ext),
        "project: &: sum(size:)"
    );
    assert_eq!(
        remove_nest_type("project: &: extension: &: sum(size:)", &proj),
        "extension: &: sum(size:)"
    );
    assert_eq!(
        remove_nest_type("a:1 | project: &: status:todo", &proj),
        "a:1 | status:todo"
    );
}

#[test]
fn analyze_and_remove_func_operands_keep_bare_and_func_distinct() {
    let todo = parse_tag("status:todo").unwrap();
    let done = parse_tag("status:done").unwrap();
    let proj = TagType::from("project");
    let size = TagType::from("size");

    let mixed = analyze_query_chips("status:todo | count(status:todo)");
    assert!(mixed.has_non_or());
    assert_eq!(
        mixed.tag_role_for(QueryFunc::Id, &todo),
        Some(ChipQueryRole::Or)
    );
    assert_eq!(
        mixed.tag_role_for(QueryFunc::Count, &todo),
        Some(ChipQueryRole::Or)
    );

    let and_q = analyze_query_chips("status:todo & count(status:done)");
    assert_eq!(
        and_q.tag_role_for(QueryFunc::Count, &done),
        Some(ChipQueryRole::And)
    );

    let diff_q = analyze_query_chips("status:todo - count(status:done)");
    assert_eq!(
        diff_q.tag_role_for(QueryFunc::Count, &done),
        Some(ChipQueryRole::Not)
    );

    let nest_sum = analyze_query_chips("project: &: sum(size:)");
    assert_eq!(
        nest_sum.type_role_for(QueryFunc::Id, &proj),
        Some(ChipQueryRole::Nest)
    );
    assert_eq!(
        nest_sum.type_role_for(QueryFunc::Sum, &size),
        Some(ChipQueryRole::Or)
    );

    let eval_q = analyze_query_chips("q(status:todo)");
    assert_eq!(
        eval_q.tag_role_for(QueryFunc::Eval, &todo),
        Some(ChipQueryRole::Or)
    );

    assert_eq!(
        remove_func_tag(
            "status:todo | count(status:todo)",
            ChipQueryRole::Or,
            QueryFunc::Count,
            &todo,
        ),
        "status:todo"
    );
    assert_eq!(
        remove_func_tag(
            "count(status:todo)",
            ChipQueryRole::Or,
            QueryFunc::Count,
            &todo,
        ),
        STAR_QUERY
    );
    assert_eq!(
        remove_func_tag(
            "status:todo & count(status:done)",
            ChipQueryRole::And,
            QueryFunc::Count,
            &done,
        ),
        "status:todo"
    );
    assert_eq!(
        remove_func_tag(
            "status:todo - count(status:done)",
            ChipQueryRole::Not,
            QueryFunc::Count,
            &done,
        ),
        "status:todo"
    );
    assert_eq!(
        remove_func_type(
            "project: &: sum(size:)",
            ChipQueryRole::Or,
            QueryFunc::Sum,
            &size,
        ),
        "project:"
    );
    assert_eq!(
        remove_func_tag(
            "q(status:todo) | status:todo",
            ChipQueryRole::Or,
            QueryFunc::Eval,
            &todo,
        ),
        "status:todo"
    );
}
