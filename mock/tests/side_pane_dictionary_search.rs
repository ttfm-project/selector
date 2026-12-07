use std::rc::Rc;
use std::time::Instant;

use relm4::gtk;
use ttfm::TagType;

use crate::app::Msg;
use crate::model::db::{Db, TagCursor, TagFilter, TAG_PAGE};
use crate::model::tags::parse_tag;
use crate::ui::overlay::Panel;
use crate::ui::side::{Side, SideTab, TagList};
use crate::ui::Ctx;

fn collect_tags(
    page_at: impl Fn(TagCursor) -> crate::model::db::Page<ttfm::TypedTag>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = Some(TagCursor::default());
    while let Some(at) = cursor {
        let page = page_at(at);
        assert!(page.entries.len() <= TAG_PAGE);
        out.extend(page.entries.iter().map(|tag| tag.to_string()));
        cursor = page.next;
    }
    out
}

fn collect_types(db: &Db, filter: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = Some(TagCursor::default());
    while let Some(at) = cursor {
        let page = db.type_page(filter, at);
        assert!(page.entries.len() <= TAG_PAGE);
        out.extend(page.entries.iter().map(|t| t.to_string()));
        cursor = page.next;
    }
    out
}

#[test]
fn right_pane_search_uses_fast_dictionary_lookup() {
    crate::on_gtk_thread(run_right_pane_search);
}

fn run_right_pane_search() {
    let db = Rc::new(Db::with_samples().unwrap());
    let (tx, _rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db: db.clone(),
        panel: Panel::new(&overlay),
    };
    let side = Side::new(&ctx);
    assert_eq!(side.tab(), SideTab::Tags);

    let setup_started = Instant::now();
    for index in 0..25 {
        let tag = parse_tag(&format!("bulk:n{index:02}")).unwrap();
        assert!(db.create_tag(&tag).unwrap());
    }
    let spaced = parse_tag("project:\"two words\"").unwrap();
    assert!(db.create_tag(&spaced).unwrap());
    assert!(db.create_type(&TagType::from("mood")).unwrap());
    let setup_elapsed = setup_started.elapsed();
    assert!(
        setup_elapsed.as_secs_f64() < 5.0,
        "creating definitions took too long: {setup_elapsed:?}"
    );

    let started = Instant::now();
    side.show_inspector(0, Vec::new(), 1);
    side.load_more(TagList::System);
    side.show_types_tab();
    side.load_more(TagList::User);
    side.load_more(TagList::System);
    side.show_tags_tab();

    let all_user =
        collect_tags(|at| db.user_tag_page(&TagFilter::default(), at));
    assert_eq!(all_user.len(), 30);
    assert!(all_user.contains(&"project:two words".to_string()));

    let filtered_user =
        collect_tags(|at| db.user_tag_page(&TagFilter::new("", "sel"), at));
    assert_eq!(filtered_user, ["project:selector"]);

    let sys_by_type =
        collect_tags(|at| db.system_tag_page(&TagFilter::new("ext", "to"), at));
    assert_eq!(sys_by_type, ["extension:toml"]);

    let sys_by_label =
        collect_tags(|at| db.system_tag_page(&TagFilter::new("", "toml"), at));
    assert!(sys_by_label.contains(&"extension:toml".to_string()));

    let all_types = collect_types(&db, "");
    assert!(all_types.contains(&"mood".to_string()));
    assert_eq!(collect_types(&db, "moo"), ["mood"]);

    assert!(db.knows_tag(&spaced));
    assert!(!db.knows_tag(&parse_tag("brandnew:missing").unwrap()));
    assert!(db.knows_type(&TagType::from("mood")));
    assert!(!db.knows_type(&TagType::from("unknown_type")));

    let elapsed = started.elapsed();
    assert!(
        elapsed.as_secs_f64() < 2.0,
        "right pane dictionary search took too long: {elapsed:?}"
    );
}
