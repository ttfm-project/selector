use crate::model::drop_plan::{drop_branches, merged, Branch};

fn plan(query: &str) -> Vec<Branch> {
    drop_branches(query).unwrap()
}

#[test]
fn unparsable_drop_query_reports_an_error() {
    assert!(drop_branches("(a:x").is_err());
}

fn texts(tags: &[ttfm::TypedTag]) -> Vec<String> {
    tags.iter().map(|t| t.to_string()).collect()
}

#[test]
fn or_query_offers_each_branch() {
    let branches = plan("a:x & b:y | c:z");
    assert_eq!(branches.len(), 2);
    assert_eq!(texts(&branches[0].add), ["a:x", "b:y"]);
    assert_eq!(texts(&branches[1].add), ["c:z"]);
    assert_eq!(branches[0].label(), "a:x & b:y");
    assert_eq!(texts(&merged(&branches).add), ["a:x", "b:y", "c:z"]);
}

#[test]
fn parentheses_multiply_out_into_branches() {
    let branches = plan("(a:x | b:y) & c:z");
    assert_eq!(texts(&branches[0].add), ["a:x", "c:z"]);
    assert_eq!(texts(&branches[1].add), ["b:y", "c:z"]);
}

#[test]
fn difference_removes_the_right_side() {
    let [branch] = &plan("a:x - status:done")[..] else {
        panic!("expected one branch");
    };
    assert_eq!(texts(&branch.add), ["a:x"]);
    assert_eq!(texts(&branch.remove), ["status:done"]);
    assert_eq!(branch.label(), "a:x - status:done");
}

#[test]
fn difference_applies_to_every_preceding_branch() {
    let branches = plan("a:x | b:y - e:z");
    assert!(branches.iter().all(|b| texts(&b.remove) == ["e:z"]));
}

#[test]
fn query_without_exact_user_tags_is_a_no_op() {
    assert!(plan("*:*").is_empty());
    assert!(plan("project:*").is_empty());
    assert!(plan("size:>100").is_empty());
    assert!(plan("extension:rs").is_empty());
}

#[test]
fn not_equal_comparison_removes_the_tag() {
    let [branch] = &plan("status: :^= done")[..] else {
        panic!("expected one branch");
    };
    assert!(branch.add.is_empty());
    assert_eq!(texts(&branch.remove), ["status:done"]);
}

#[test]
fn not_equal_combines_with_and_branches() {
    let [branch] = &plan("a:x & status: :^= done")[..] else {
        panic!("expected one branch");
    };
    assert_eq!(texts(&branch.add), ["a:x"]);
    assert_eq!(texts(&branch.remove), ["status:done"]);
}

#[test]
fn other_comparisons_stay_no_op() {
    assert!(plan("rank:>3").is_empty());
    assert!(plan("size: :^= 10").is_empty());
    assert!(plan("rank:>1 & rank:<3").is_empty());
}
