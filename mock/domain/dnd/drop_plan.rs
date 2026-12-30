use ttfm::query::{BasicOp, ComparisonNode, ComparisonOp, Operand};
use ttfm::{QueryNode, TypedTag};

use crate::domain::tags::{is_drop_addable, is_droppable};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Branch {
    pub add: Vec<TypedTag>,
    pub remove: Vec<TypedTag>,
}

impl Branch {
    pub fn label(&self) -> String {
        let added = self.add.iter().map(|tag| tag.to_string());
        let removed = self.remove.iter().map(|tag| format!("- {tag}"));
        let added = added.collect::<Vec<_>>().join(" & ");
        std::iter::once(added)
            .chain(removed)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn merge(&mut self, other: &Branch) {
        extend_unique(&mut self.add, &other.add);
        extend_unique(&mut self.remove, &other.remove);
    }
}

pub fn merged(branches: &[Branch]) -> Branch {
    let mut all = Branch::default();
    for branch in branches {
        all.merge(branch);
    }
    all
}

pub fn drop_branches(query: &str) -> Result<Vec<Branch>, String> {
    let node = ttfm::query::parse_nowarn(query.trim())
        .map_err(|error| error.to_string())?;
    let mut branches: Vec<Branch> = branches_of(&node)
        .into_iter()
        .filter(|b| !b.add.is_empty() || !b.remove.is_empty())
        .collect();
    branches.dedup();
    Ok(branches)
}

fn branches_of(node: &QueryNode) -> Vec<Branch> {
    match node {
        QueryNode::TypedTag(tag) => vec![leaf(tag.clone())],
        QueryNode::ColumnMatch { tag, label } => {
            vec![leaf(TypedTag::retag(*tag, label))]
        }
        QueryNode::Or(children) => {
            children.iter().flat_map(branches_of).collect()
        }
        QueryNode::And(children) => {
            children.iter().fold(vec![Branch::default()], |acc, child| {
                cross(&acc, &branches_of(child))
            })
        }
        QueryNode::Difference(left, right) => {
            subtract(branches_of(left), &branches_of(right))
        }
        QueryNode::Comparison(comparison) => vec![Branch {
            add: Vec::new(),
            remove: not_equal_tag(comparison).into_iter().collect(),
        }],
        _ => vec![Branch::default()],
    }
}

fn not_equal_tag(comparison: &ComparisonNode) -> Option<TypedTag> {
    let Operand::TypeRef(tag_type) = &comparison.first else {
        return None;
    };
    let [(op, Operand::Literal(label))] = comparison.rest.as_slice() else {
        return None;
    };
    let (ComparisonOp::Scalar(basic) | ComparisonOp::Label(basic)) = op;
    let tag = TypedTag::new(tag_type.clone(), label.as_str().as_str());
    (*basic == BasicOp::Ne && is_droppable(&tag)).then_some(tag)
}

fn leaf(tag: TypedTag) -> Branch {
    Branch {
        add: is_drop_addable(&tag).then_some(tag).into_iter().collect(),
        remove: Vec::new(),
    }
}

fn cross(left: &[Branch], right: &[Branch]) -> Vec<Branch> {
    let mut product = Vec::new();
    for a in left {
        for b in right {
            let mut branch = a.clone();
            branch.merge(b);
            product.push(branch);
        }
    }
    product
}

fn subtract(mut left: Vec<Branch>, right: &[Branch]) -> Vec<Branch> {
    let removed: Vec<TypedTag> = right
        .iter()
        .flat_map(|branch| {
            branch.add.iter().filter(|t| is_droppable(t)).cloned()
        })
        .collect();
    for branch in &mut left {
        extend_unique(&mut branch.remove, &removed);
    }
    left
}

fn extend_unique(target: &mut Vec<TypedTag>, extra: &[TypedTag]) {
    for tag in extra {
        if !target.contains(tag) {
            target.push(tag.clone());
        }
    }
}
