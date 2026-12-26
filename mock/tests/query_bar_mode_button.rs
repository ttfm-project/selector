use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;
use ttfm::TagType;

use crate::app::Msg;
use crate::model::db::Db;
use crate::model::dnd::{resolve_drop, DropAction, Origin, Payload, Zone};
use crate::model::query::{QueryBar, QueryFunc, STAR_QUERY};
use crate::model::tags::{id_query, parse_tag};
use crate::ui::bar::Bar;
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

#[test]
fn mode_button_uses_symbolic_icons_outside_left_of_query_bar() {
    crate::on_gtk_thread(run_query_bar_mode_button);
}

fn run_query_bar_mode_button() {
    let db = Db::shared_samples();
    let (tx, _rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let bar = Bar::new(&ctx);
    let title = bar
        .header
        .title_widget()
        .and_downcast::<gtk::Box>()
        .unwrap();
    let mode = title.first_child().and_downcast::<gtk::Button>().unwrap();
    assert_eq!(mode.parent().as_ref(), Some(title.upcast_ref()));
    let frame = mode.next_sibling().unwrap();
    assert!(frame.has_css_class("ttql-input-box"));
    assert!(mode.label().is_none());
    assert_eq!(mode.icon_name().as_deref(), Some("input-keyboard-symbolic"));

    let mut query = QueryBar::new(STAR_QUERY);
    bar.show(&query);
    assert_eq!(mode.icon_name().as_deref(), Some("input-keyboard-symbolic"));

    query.raw_mode = true;
    bar.show(&query);
    assert!(mode.label().is_none());
    assert_eq!(mode.icon_name().as_deref(), Some("view-app-grid-symbolic"));

    let theme = gtk::IconTheme::for_display(&mode.display());
    assert!(theme.has_icon("input-keyboard-symbolic"));
    assert!(theme.has_icon("view-app-grid-symbolic"));
}

#[test]
fn query_bar_paste_joins_multiline_tags_with_pipe() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&ctx);
        let mut query = QueryBar::new(STAR_QUERY);
        query.raw_mode = true;
        bar.show(&query);

        let entry = super::helpers::descendants(bar.header.upcast_ref())
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Entry>().ok())
            .expect("raw query entry must exist");
        let _win = crate::test_window(700, 120, &bar.header);
        entry.grab_focus();
        entry.set_text("");

        let display = WidgetExt::display(&entry);
        display
            .clipboard()
            .set_text("item_id:File(0)\nitem_id:File(1)");
        let delegate = entry.delegate().expect("entry delegate must exist");
        delegate.emit_by_name::<()>("paste-clipboard", &[]);
        assert!(
            crate::pump_until(std::time::Duration::from_secs(2), || {
                entry.text() == "item_id:File(0) | item_id:File(1)"
            }),
            "got {:?}",
            entry.text()
        );
    });
}

fn select_adder_join(
    bar: &Bar,
    overlay: &gtk::Overlay,
    target_op: &str,
) -> gtk::Button {
    let join_btn = super::helpers::named(&bar.header, "query-adder-join")
        .downcast::<gtk::Button>()
        .expect("#query-adder-join button must exist");
    join_btn.emit_clicked();
    super::helpers::pump(std::time::Duration::from_millis(20));
    let choice = super::helpers::descendants(overlay.upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .find(|b| b.label().as_deref() == Some(target_op))
        .unwrap_or_else(|| panic!("join choice {target_op} must exist"));
    choice.emit_clicked();
    super::helpers::pump(std::time::Duration::from_millis(20));
    join_btn
}

fn apply_drop_with_bar(
    bar: &Bar,
    query: &QueryBar,
    payload: Payload,
) -> String {
    let res =
        resolve_drop(payload, &Zone::Query, QueryFunc::Id, |_| None).unwrap();
    let op = bar.drop_join_operator();
    let next = match res.action {
        DropAction::AppendQueryOperands { operands, .. } => {
            query.appended_with(op, &operands)
        }
        DropAction::AppendQueryIds(ids) => {
            let ops: Vec<String> =
                ids.iter().map(|id| id_query(&[*id])).collect();
            query.appended_chain_with(op, &ops)
        }
        other => panic!("unexpected action: {other:?}"),
    };
    bar.reset_join_operator();
    next
}

#[test]
fn query_bar_drop_uses_adder_join_operator_and_resets() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&ctx);
        overlay.set_child(Some(&bar.header));
        let _win = crate::test_window(760, 140, &overlay);

        let mut query = QueryBar::new("status:todo");
        bar.show(&query);
        assert_eq!(bar.drop_join_operator(), "&");

        let tag_done = parse_tag("status:done").unwrap();
        let tag_wip = parse_tag("status:wip").unwrap();
        let ty_proj = TagType::from("project");

        // Selecting '|' applies to single tag, multi tags, type, operand, IDs.
        let join_btn = select_adder_join(&bar, &overlay, "|");
        assert_eq!(join_btn.label().as_deref(), Some("|"));
        assert_eq!(bar.drop_join_operator(), "|");
        assert_eq!(
            apply_drop_with_bar(
                &bar,
                &query,
                Payload::Tag(tag_done.clone(), Origin::Library),
            ),
            "status:todo | status:done"
        );
        assert_eq!(bar.drop_join_operator(), "&");
        assert_eq!(join_btn.label().as_deref(), Some("&"));

        select_adder_join(&bar, &overlay, "|");
        assert_eq!(
            apply_drop_with_bar(
                &bar,
                &query,
                Payload::Tags(
                    vec![tag_done.clone(), tag_wip.clone()],
                    Origin::Library,
                ),
            ),
            "status:todo | status:done | status:wip"
        );
        assert_eq!(bar.drop_join_operator(), "&");

        select_adder_join(&bar, &overlay, "|");
        assert_eq!(
            apply_drop_with_bar(
                &bar,
                &query,
                Payload::Type(ty_proj.clone(), Origin::Library),
            ),
            "status:todo | project:"
        );

        select_adder_join(&bar, &overlay, "|");
        assert_eq!(
            apply_drop_with_bar(
                &bar,
                &query,
                Payload::Operand("count(status:)".into()),
            ),
            "status:todo | count(status:)"
        );

        select_adder_join(&bar, &overlay, "|");
        let ids = vec![ItemId::Stored(1), ItemId::Stored(2)];
        assert_eq!(
            apply_drop_with_bar(&bar, &query, Payload::Items(ids.clone())),
            format!(
                "status:todo | {} | {}",
                id_query(&[ids[0]]),
                id_query(&[ids[1]])
            )
        );

        // Selecting '-' subtracts tags, multi tags, and IDs; resets to '&'.
        select_adder_join(&bar, &overlay, "-");
        assert_eq!(bar.drop_join_operator(), "-");
        assert_eq!(
            apply_drop_with_bar(
                &bar,
                &query,
                Payload::Tag(tag_done, Origin::Library),
            ),
            "status:todo - status:done"
        );
        assert_eq!(bar.drop_join_operator(), "&");

        select_adder_join(&bar, &overlay, "-");
        assert_eq!(
            apply_drop_with_bar(&bar, &query, Payload::Items(ids.clone())),
            format!(
                "status:todo - {} - {}",
                id_query(&[ids[0]]),
                id_query(&[ids[1]])
            )
        );

        // Raw mode and blank query always yield '&'.
        select_adder_join(&bar, &overlay, "|");
        query.raw_mode = true;
        bar.show(&query);
        assert_eq!(bar.drop_join_operator(), "&");

        let blank = QueryBar::new(STAR_QUERY);
        bar.show(&blank);
        assert_eq!(bar.drop_join_operator(), "&");
    });
}
