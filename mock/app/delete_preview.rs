use ttfm::{TagType, TypedTag};

use crate::browser::DeleteBannerIcon;
use crate::domain::db::DeleteSummary;
use crate::domain::tags::tag_exact_search_query;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeleteTargetKind {
    Items,
    Tags(Vec<TypedTag>),
    Types(Vec<TagType>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DeletePreview {
    pub(in crate::app) target: DeleteTargetKind,
    pub(in crate::app) summary: DeleteSummary,
    pub(in crate::app) preview_query: Option<String>,
}

pub(crate) fn delete_preview_query(
    target: &DeleteTargetKind,
) -> Option<String> {
    match target {
        DeleteTargetKind::Items => None,
        DeleteTargetKind::Tags(tags) => Some(
            tags.iter()
                .map(tag_exact_search_query)
                .collect::<Vec<_>>()
                .join(" | "),
        ),
        DeleteTargetKind::Types(types) => Some(
            types
                .iter()
                .map(|ty| format!("{ty}:*"))
                .collect::<Vec<_>>()
                .join(" | "),
        ),
    }
}

pub(crate) fn delete_preview_banner_icon(
    target: &DeleteTargetKind,
) -> DeleteBannerIcon {
    match target {
        DeleteTargetKind::Items => DeleteBannerIcon::Items,
        DeleteTargetKind::Tags(_) => DeleteBannerIcon::Tags,
        DeleteTargetKind::Types(_) => DeleteBannerIcon::Types,
    }
}

fn library_banner_texts(
    kind_noun: &str,
    def_counts: String,
    kept_note: &str,
    names: &str,
    summary: DeleteSummary,
    selected: usize,
) -> (String, String, bool) {
    if summary.affected_items == 0 {
        return (
            format!("{kind_noun} {names} を削除する"),
            format!("対象アイテム: 0 件 / {def_counts}"),
            true,
        );
    }
    let btn = format!(
        "選択した {selected} 件のアイテムから{kind_noun} {names} を除去"
    );
    if selected >= summary.affected_items {
        let detail = format!(
            "対象アイテム: {} 件 / {def_counts}\
             （{names} {kind_noun}は完全に消去されます）",
            summary.affected_items
        );
        return (btn, detail, true);
    }
    if selected > 0 {
        let detail = format!(
            "選択中: {selected} / {} 件（{kept_note}）",
            summary.affected_items
        );
        return (btn, detail, true);
    }
    let detail = format!(
        "選択中: 0 / {} 件（対象アイテムを選択してください）",
        summary.affected_items
    );
    (btn, detail, false)
}

pub(crate) fn delete_preview_banner_texts(
    target: &DeleteTargetKind,
    summary: DeleteSummary,
    selected_count: usize,
) -> (String, String, bool) {
    match target {
        DeleteTargetKind::Items => (
            format!("選択した {selected_count} 件のアイテムを削除する"),
            format!("削除対象: {selected_count} 件"),
            selected_count > 0,
        ),
        DeleteTargetKind::Tags(tags) => {
            let names = tags
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let defs = format!("定義削除: {} 件", summary.stored_tag_defs);
            library_banner_texts(
                "タグ",
                defs,
                "タグ定義は残ります",
                &names,
                summary,
                selected_count,
            )
        }
        DeleteTargetKind::Types(types) => {
            let names = types
                .iter()
                .map(|ty| format!("{ty}:"))
                .collect::<Vec<_>>()
                .join(", ");
            let defs = format!(
                "タグ定義: {} 件 / Type 定義: {} 件",
                summary.stored_tag_defs, summary.stored_type_defs
            );
            library_banner_texts(
                "タイプ",
                defs,
                "Type 定義は残ります",
                &names,
                summary,
                selected_count,
            )
        }
    }
}
