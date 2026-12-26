use super::*;

#[test]
fn stored_type_and_tag_focus_cache_resolves_and_opens_focus_card() {
    crate::on_gtk_thread(run_stored_type_and_tag_focus);
}

fn run_stored_type_and_tag_focus() {
    let (ctx, overlay, _seen) = setup_mutable();
    let items_ui = Items::new(&ctx);
    overlay.set_child(Some(&items_ui.root));
    let _win = crate::test_window(900, 600, &overlay);

    let mood = TagType::from("mood");
    assert!(ctx.db.create_type(&mood).unwrap());
    let type_item = ctx.db.find_type_item(&mood).unwrap();
    let beta = parse_tag("project:beta").unwrap();
    assert!(ctx.db.create_tag(&beta).unwrap());
    let tag_item = ctx.db.find_tag_item(&beta).unwrap();

    let file_items = ctx.db.items("item_kind:file").unwrap();
    assert!(!file_items.is_empty());

    // Stored Type item resolves from focus cache and opens focus card.
    let focus_ids = vec![type_item.id];
    let resolved_type = resolve_focused_items(
        &ctx.db,
        &file_items,
        &focus_ids,
        std::slice::from_ref(&type_item),
    );
    assert_eq!(resolved_type, vec![type_item]);
    items_ui.show(false, false, &resolved_type, Some(false), None);
    pump(Duration::from_millis(20));
    let labels: Vec<String> = focus_card_buttons(&items_ui.root)
        .iter()
        .filter_map(button_text)
        .collect();
    assert!(labels.iter().any(|l| l == "選択"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "& 追加"), "{labels:?}");

    // Stored Tag item resolves from focus cache and opens focus card.
    let focus_tag_ids = vec![tag_item.id];
    let resolved_tag = resolve_focused_items(
        &ctx.db,
        &file_items,
        &focus_tag_ids,
        std::slice::from_ref(&tag_item),
    );
    assert_eq!(resolved_tag, vec![tag_item]);
    items_ui.show(false, false, &resolved_tag, Some(false), None);
    pump(Duration::from_millis(20));
    let labels: Vec<String> = focus_card_buttons(&items_ui.root)
        .iter()
        .filter_map(button_text)
        .collect();
    assert!(labels.iter().any(|l| l == "選択"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "& 追加"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "削除"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "仮留"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "▾"), "{labels:?}");
}

#[test]
fn query_bar_compacts_same_length_labels_only_when_overflowing() {
    crate::on_gtk_thread(run_query_bar_compacts_when_overflowing);
}

fn run_query_bar_compacts_when_overflowing() {
    let (ctx, overlay, _seen) = setup();
    let long_path = "/workspace/selector/mock/module";
    let bar_wide = Bar::new(&ctx);
    let root_wide = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root_wide.append(&bar_wide.header);
    overlay.set_child(Some(&root_wide));
    let _win = crate::test_window(1100, 200, &overlay);

    let single_query = QueryBar::new(&format!("parentdir:{long_path}"));
    bar_wide.show(&single_query);
    pump(Duration::from_millis(30));
    assert!(
        visible_label_identicons(bar_wide.header.upcast_ref()).is_empty(),
        "single fitting query block must not compact"
    );
    assert!(
        visible_label_texts(bar_wide.header.upcast_ref())
            .iter()
            .any(|t| t == long_path),
        "single fitting label must stay full text"
    );
    let id_query =
        QueryBar::new("item_id:2305843009213693952 & file_id:987654321");
    bar_wide.show(&id_query);
    pump(Duration::from_millis(30));
    let id_icons = visible_label_identicons(bar_wide.header.upcast_ref());
    assert_eq!(id_icons.len(), 1, "only file_id always identiconizes");
    assert!(id_icons
        .iter()
        .all(|i| i.content_width() == 20 && i.content_height() == 12));
    let origin_icons: Vec<gtk::Image> =
        descendants(bar_wide.header.upcast_ref())
            .into_iter()
            .filter(|w| w.has_css_class("origin-id-icon") && w.is_visible())
            .filter_map(|w| w.downcast::<gtk::Image>().ok())
            .collect();
    assert_eq!(origin_icons.len(), 1, "{origin_icons:?}");
    assert_eq!(
        origin_icons[0].icon_name().as_deref(),
        Some("text-x-generic-symbolic")
    );
    let id_texts = visible_label_texts(bar_wide.header.upcast_ref());
    assert!(id_texts.iter().any(|t| t == "item_id:"), "{id_texts:?}");
    assert!(id_texts.iter().any(|t| t == "0"), "{id_texts:?}");
    assert!(id_texts.iter().any(|t| t == "file_id:"), "{id_texts:?}");

    let local_q = QueryBar::new("item_id:File(1) & filelink:File(2)");
    bar_wide.show(&local_q);
    pump(Duration::from_millis(30));
    assert!(
        visible_label_identicons(bar_wide.header.upcast_ref()).is_empty(),
        "item_id and filelink use origin icons instead of identicons"
    );
    let local_icons: Vec<gtk::Image> =
        descendants(bar_wide.header.upcast_ref())
            .into_iter()
            .filter(|w| w.has_css_class("origin-id-icon") && w.is_visible())
            .filter_map(|w| w.downcast::<gtk::Image>().ok())
            .collect();
    assert_eq!(local_icons.len(), 2, "{local_icons:?}");
    assert!(local_icons
        .iter()
        .all(|i| i.icon_name().as_deref() == Some("text-x-generic-symbolic")));
    let local_texts = visible_label_texts(bar_wide.header.upcast_ref());
    assert!(local_texts.iter().any(|t| t == "1"), "{local_texts:?}");
    assert!(local_texts.iter().any(|t| t == "2"), "{local_texts:?}");
    drop(_win);

    let (ctx2, overlay2, _seen2) = setup();
    let bar_narrow = Bar::new(&ctx2);
    let root_narrow = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root_narrow.append(&bar_narrow.header);
    overlay2.set_child(Some(&root_narrow));
    let _win = crate::test_window(700, 200, &overlay2);

    let multi_query = QueryBar::new(
        "status:a & (project:alpha_01 | project:bravo_01 | \
             project:delta_01 | project:gamma_01 | project:omega_01)",
    );
    bar_narrow.show(&multi_query);
    pump(Duration::from_millis(30));

    let icons = visible_label_identicons(bar_narrow.header.upcast_ref());
    assert_eq!(icons.len(), 5, "all equal-length project labels compact");
    assert!(icons
        .iter()
        .all(|icon| icon.content_width() == 20 && icon.content_height() == 12));
    let texts = visible_label_texts(bar_narrow.header.upcast_ref());
    assert!(texts.iter().any(|t| t == "a"), "{texts:?}");
    assert_eq!(texts.iter().filter(|t| *t == "project:").count(), 5);
}

#[test]
fn bottom_pane_compacts_same_length_labels_before_hiding_overflow() {
    crate::on_gtk_thread(run_bottom_pane_label_compaction);
}

fn run_bottom_pane_label_compaction() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&side.stage);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(700, 400, &overlay);

    let long_item = "very_long_document_name_for_single_stage_test.pdf";
    let mut single = StageShelf::default();
    single.push_explicit(Staged::single_item(
        ItemId::Stored(50),
        long_item.into(),
    ));
    side.show_stage(&single, false);
    pump(Duration::from_millis(30));
    assert!(
        visible_label_identicons(side.stage.upcast_ref()).is_empty(),
        "single stage item fitting width must not compact"
    );
    assert!(
        visible_label_texts(side.stage.upcast_ref())
            .iter()
            .any(|t| t == long_item),
        "single fitting stage item must display full text"
    );
    drop(_win);

    let (ctx2, overlay2, _seen2) = setup();
    let side2 = Side::new(&ctx2);
    let root2 = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root2.append(&side2.stage);
    overlay2.set_child(Some(&root2));
    let _win = crate::test_window(620, 400, &overlay2);

    let mut shelf = StageShelf::default();
    shelf.push_explicit(Staged::single_tag(parse_tag("status:ok").unwrap()));
    shelf.push_explicit(Staged::single_tag(
        parse_tag("project:long_alpha_12").unwrap(),
    ));
    shelf.push_explicit(Staged::single_tag(
        parse_tag("project:long_bravo_12").unwrap(),
    ));
    shelf.push_explicit(Staged::Items(vec![
        (ItemId::Stored(51), "staged_stack_doc.txt".into()),
        (ItemId::Stored(52), "second.txt".into()),
    ]));
    shelf.push_explicit(Staged::single_type(TagType::from(
        "very_long_overflow_type_name",
    )));
    side2.show_stage(&shelf, false);
    pump(Duration::from_millis(30));

    let chips = stage_chip_buttons(&side2.stage);
    assert_eq!(chips.len(), 5);
    assert_eq!(
        visible_label_identicons(chips[1].upcast_ref()).len(),
        1,
        "first equal-length long tag must compact"
    );
    assert_eq!(
        visible_label_identicons(chips[2].upcast_ref()).len(),
        1,
        "second equal-length long tag must compact simultaneously"
    );
    assert!(
        visible_label_identicons(chips[0].upcast_ref()).is_empty(),
        "short tag must stay uncompacted"
    );
    let texts1 = visible_label_texts(chips[1].upcast_ref());
    assert!(texts1.iter().any(|t| t == "project:"), "{texts1:?}");
    assert_eq!(
        chips[1].tooltip_text().as_deref(),
        Some("project:long_alpha_12")
    );
    let texts3 = visible_label_texts(chips[3].upcast_ref());
    assert!(texts3.iter().any(|t| t.contains("(+1)")), "{texts3:?}");
    assert!(!chips[4].is_visible(), "overflow tail still hides cleanly");
}

#[test]
fn right_pane_and_card_compact_overflowing_tags_while_focus_shows_full() {
    crate::on_gtk_thread(run_right_pane_card_and_focus_tags);
}

fn run_right_pane_card_and_focus_tags() {
    let long_val = "very_long_identifier_that_exceeds_right_pane_width_12345";
    let long_tag = parse_tag(&format!("project:{long_val}")).unwrap();
    let short_tag = parse_tag("status:todo").unwrap();
    let kind_tag = parse_tag("item_kind:file").unwrap();

    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
    let mut item = Item::new_empty(ItemId::Stored(901), ttfm::ItemKind::File);
    item.tags.push(short_tag.clone(), ttfm::Origin::User);
    item.tags.push(long_tag.clone(), ttfm::Origin::User);
    item.tags.push(kind_tag, ttfm::Origin::Builtin);

    let inspector_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    side.inspector.set_hexpand(true);
    inspector_box.append(&side.inspector);
    overlay.set_child(Some(&inspector_box));
    let _win = crate::test_window(280, 500, &overlay);

    side.show_inspector(
        1,
        vec![(short_tag.clone(), 1), (long_tag.clone(), 1)],
        1,
    );
    pump(Duration::from_millis(30));

    let short_chip = find_tag_chip(&side.inspector, "status:todo");
    let long_text = long_tag.to_string();
    let long_chip = find_tag_chip(&side.inspector, &long_text);
    assert!(visible_label_identicons(&short_chip).is_empty());
    assert_eq!(visible_label_identicons(&long_chip).len(), 1);
    let long_visible = visible_label_texts(&long_chip);
    assert!(long_visible.iter().any(|t| t == "project:"));
    drop(_win);

    // Wide right pane shows full text without identicon.
    let (ctx_w, overlay_w, _) = setup();
    let side_w = Side::new(&ctx_w);
    side_w.inspector.set_hexpand(true);
    overlay_w.set_child(Some(&side_w.inspector));
    let _win = crate::test_window(900, 500, &overlay_w);
    side_w.show_inspector(
        1,
        vec![(short_tag.clone(), 1), (long_tag.clone(), 1)],
        1,
    );
    pump(Duration::from_millis(30));
    let wide_long = find_tag_chip(&side_w.inspector, &long_text);
    assert!(
        visible_label_identicons(&wide_long).is_empty(),
        "wide right pane must show full tag text"
    );
    drop(_win);

    // Center pane card shows tag icons with tooltips; Focus Card keeps chips off.
    let (ctx_i, overlay_i, _) = setup();
    let items_ui = Items::new(&ctx_i);
    let items_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    items_box.append(&items_ui.root);
    overlay_i.set_child(Some(&items_box));
    let _win = crate::test_window(900, 600, &overlay_i);

    items_ui.set_items(std::slice::from_ref(&item), false);
    items_ui.set_grid_size(crate::model::view_prefs::CardSize::IconLarge);
    items_ui.show(false, false, &[], None, None);
    pump(Duration::from_millis(30));
    let card = item_card_widget(&items_ui.root, &item);
    let card_icons: Vec<gtk::Widget> = descendants(&card)
        .into_iter()
        .filter(|w| w.has_css_class("card-tag-icon"))
        .collect();
    assert_eq!(card_icons.len(), 4);
    assert_eq!(card_icons[0].tooltip_text().as_deref(), Some("status:todo"));
    assert_eq!(
        card_icons[1].tooltip_text().as_deref(),
        Some(long_text.as_str())
    );

    items_ui.show(false, false, std::slice::from_ref(&item), Some(false), None);
    pump(Duration::from_millis(25));
    let focus = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .expect("focus card must exist");
    assert!(descendants(&focus)
        .into_iter()
        .all(|w| !w.has_css_class("tag-chip")
            && !w.has_css_class("tag-chip-forbidden")));
    assert!(!visible_label_texts(&focus).iter().any(|t| t == &long_text));
}

#[test]
fn status_bar_ellipsizes_long_item_id_query_without_expanding_window() {
    crate::on_gtk_thread(run_status_bar_ellipsize_check);
}

fn run_status_bar_ellipsize_check() {
    let status = gtk::Label::new(Some("準備完了"));
    crate::app::configure_status_label(&status);
    let ids: Vec<String> = (0..10)
        .map(|n| format!("item_id:{}", 2_305_843_009_213_693_952_i64 + n))
        .collect();
    let note = format!("クエリ実行: {}", ids.join(" | "));
    crate::app::set_status_note(&status, &note);

    assert_eq!(status.ellipsize(), gtk::pango::EllipsizeMode::End);
    assert!(status.hexpands());
    assert_eq!(status.halign(), gtk::Align::Fill);
    assert_eq!(status.xalign(), 0.0);
    assert_eq!(status.tooltip_text().as_deref(), Some(note.as_str()));
    let (min_w, _, _, _) = status.measure(gtk::Orientation::Horizontal, -1);
    assert!(
        min_w < 200,
        "long status min width must stay small: {min_w}"
    );
}

#[test]
fn id_tags_always_iconize_and_tag_copy_writes_clipboard() {
    crate::on_gtk_thread(run_id_tags_and_tag_copy);
}

fn visible_origin_id_icons(root: &gtk::Widget) -> Vec<gtk::Image> {
    descendants(root)
        .into_iter()
        .filter(|w| w.has_css_class("origin-id-icon") && w.is_visible())
        .filter_map(|w| w.downcast::<gtk::Image>().ok())
        .collect()
}

fn run_id_tags_and_tag_copy() {
    let item_tag = parse_tag("item_id:2305843009213693952").unwrap();
    let filelink_tag =
        TypedTag::new(SType::Filelink, ttfm::Origin::File.block_lo() + 5);
    let file_tag = parse_tag("file_id:987654321").unwrap();
    let plain_tag = parse_tag("status:todo").unwrap();
    let item_text = item_tag.to_string();
    let filelink_text = filelink_tag.to_string();
    let file_text = file_tag.to_string();
    assert_eq!(item_text, "item_id:File(0)");
    assert_eq!(filelink_text, "filelink:File(5)");

    // Wide stage pane uses origin icon for item_id and identicon for file_id.
    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    let items_ui = Items::new(&ctx);
    let bar = Bar::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&bar.header);
    root.append(&items_ui.root);
    root.append(&side.inspector);
    root.append(&side.stage);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(1100, 760, &overlay);

    let mut shelf = StageShelf::default();
    shelf.push_explicit(Staged::single_tag(item_tag.clone()));
    shelf.push_explicit(Staged::single_tag(file_tag.clone()));
    shelf.push_explicit(Staged::single_tag(plain_tag.clone()));
    side.show_stage(&shelf, false);
    pump(Duration::from_millis(30));
    let chips = stage_chip_buttons(&side.stage);
    assert!(visible_label_identicons(chips[0].upcast_ref()).is_empty());
    let stage_id_icons = visible_origin_id_icons(chips[0].upcast_ref());
    assert_eq!(stage_id_icons.len(), 1);
    assert_eq!(
        stage_id_icons[0].icon_name().as_deref(),
        Some("text-x-generic-symbolic")
    );
    assert!(visible_label_texts(chips[0].upcast_ref())
        .iter()
        .any(|t| t == "0"));
    assert_eq!(visible_label_identicons(chips[1].upcast_ref()).len(), 1);
    assert!(visible_label_identicons(chips[2].upcast_ref()).is_empty());
    assert!(visible_origin_id_icons(chips[2].upcast_ref()).is_empty());

    // Bottom-pane Staged::Tags context menu has "コピー".
    right_click_widget(chips[0].upcast_ref());
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec!["固定解除", "アイテムとして表示", "コピー"]
    );
    click_panel_button(&overlay, "コピー");
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::CopyText(t) if t == &item_text)),
        "{msgs:?}"
    );

    // Wide right pane uses origin icons for item_id/filelink and identicon for
    // file_id.
    side.show_inspector(
        1,
        vec![
            (item_tag.clone(), 1),
            (filelink_tag.clone(), 1),
            (file_tag.clone(), 1),
            (plain_tag.clone(), 1),
        ],
        1,
    );
    pump(Duration::from_millis(30));
    let find_any = |text: &str| {
        descendants(side.inspector.upcast_ref())
            .into_iter()
            .find(|w| {
                (w.has_css_class("tag-chip")
                    || w.has_css_class("tag-chip-forbidden"))
                    && has_chip_text(w, text)
            })
            .unwrap_or_else(|| panic!("chip {text} must exist"))
    };
    let insp_item = find_any(&item_text);
    assert!(visible_label_identicons(&insp_item).is_empty());
    let insp_item_icons = visible_origin_id_icons(&insp_item);
    assert_eq!(insp_item_icons.len(), 1);
    assert_eq!(
        insp_item_icons[0].icon_name().as_deref(),
        Some("text-x-generic-symbolic")
    );
    let insp_link = find_any(&filelink_text);
    assert!(visible_label_identicons(&insp_link).is_empty());
    let insp_link_icons = visible_origin_id_icons(&insp_link);
    assert_eq!(insp_link_icons.len(), 1);
    assert_eq!(
        insp_link_icons[0].icon_name().as_deref(),
        Some("text-x-generic-symbolic")
    );
    assert_eq!(visible_label_identicons(&find_any(&file_text)).len(), 1);
    let insp_plain = find_any("status:todo");
    assert!(visible_label_identicons(&insp_plain).is_empty());
    assert!(visible_origin_id_icons(&insp_plain).is_empty());

    // Center card shows tag icons for item_id/file_id; Focus Card omits chips.
    let mut item = Item::new_empty(ItemId::Stored(950), ttfm::ItemKind::File);
    item.tags.push(item_tag.clone(), ttfm::Origin::User);
    item.tags.push(file_tag.clone(), ttfm::Origin::User);
    items_ui.set_items(std::slice::from_ref(&item), false);
    items_ui.show(false, false, &[], None, None);
    pump(Duration::from_millis(30));
    let card = item_card_widget(&items_ui.root, &item);
    let card_icons: Vec<gtk::Widget> = descendants(&card)
        .into_iter()
        .filter(|w| w.has_css_class("card-tag-icon"))
        .collect();
    assert_eq!(card_icons.len(), 4);
    assert_eq!(
        card_icons[0].tooltip_text().as_deref(),
        Some(item_text.as_str())
    );
    assert_eq!(
        card_icons[1].tooltip_text().as_deref(),
        Some(file_text.as_str())
    );

    items_ui.show(false, false, std::slice::from_ref(&item), Some(false), None);
    pump(Duration::from_millis(40));
    let focus = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .unwrap();
    assert!(descendants(&focus)
        .into_iter()
        .all(|w| !w.has_css_class("tag-chip")
            && !w.has_css_class("tag-chip-forbidden")));
    let focus_labels = visible_label_texts(&focus);
    assert!(!focus_labels.iter().any(|t| t == &item_text));
    assert!(!focus_labels.iter().any(|t| t == &file_text));
    items_ui.show(false, false, &[], None, None);

    // Query-bar tag block right-click offers "コピー" -> Msg::CopyText.
    bar.show(&QueryBar::new(&file_text));
    pump(Duration::from_millis(40));
    let qblock = descendants(bar.header.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("query-block"))
        .expect("query block must exist");
    right_click_widget(&qblock);
    pump(Duration::from_millis(20));
    assert_eq!(panel_button_labels(&overlay), vec!["コピー", "削除"]);
    click_panel_button(&overlay, "コピー");
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::CopyText(t) if t == &file_text)),
        "{msgs:?}"
    );

    // Ctrl+C shortcut and GTK Display clipboard write roundtrip.
    let ctrl = gdk::ModifierType::CONTROL_MASK;
    let ctrl_shift = ctrl | gdk::ModifierType::SHIFT_MASK;
    assert!(matches!(
        key_action(gdk::Key::c, ctrl, false, false),
        Some(KeyAction::Emit(Msg::CopySelection))
    ));
    assert!(key_action(gdk::Key::c, ctrl_shift, false, false).is_none());
    assert!(key_action(gdk::Key::c, ctrl, true, false).is_none());
    assert!(key_action(gdk::Key::c, ctrl, false, true).is_none());

    let display = gdk::Display::default().unwrap();
    let sample = "status:todo\nproject:selector";
    crate::app::copy_text_to_clipboard(&display, sample);
    pump(Duration::from_millis(20));
    let content = display.clipboard().content().expect("clipboard text");
    let copied: String = content
        .value(String::static_type())
        .expect("string value")
        .get()
        .unwrap();
    assert_eq!(copied, sample);
}

#[test]
fn type_stack_definition_item_actions_and_tab_gestures() {
    crate::on_gtk_thread(run_type_stack_and_tab_gestures);
}

fn prepare_drag_value(widget: &gtk::Widget) -> glib::Value {
    let controllers = widget.observe_controllers();
    let source = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|obj| obj.downcast::<gtk::DragSource>().ok())
        .expect("widget must have DragSource");
    let provider: gdk::ContentProvider = source
        .emit_by_name::<Option<gdk::ContentProvider>>(
            "prepare",
            &[&4.0f64, &4.0f64],
        )
        .expect("DragSource must prepare ContentProvider");
    let types = provider.formats().types();
    let payload_type = *types
        .iter()
        .find(|t| t.name() == "SelectorPayload")
        .expect("provider must contain SelectorPayload");
    provider
        .value(payload_type)
        .expect("ContentProvider must return SelectorPayload value")
}

fn drop_value_on_query_bar(bar: &Bar, value: &glib::Value) {
    use relm4::gtk::glib::translate::ToGlibPtr;

    let target = descendants(bar.header.upcast_ref())
        .into_iter()
        .find_map(|w| {
            let controllers = w.observe_controllers();
            (0..controllers.n_items())
                .filter_map(|i| controllers.item(i))
                .find_map(|obj| obj.downcast::<gtk::DropTarget>().ok())
        })
        .expect("Bar must have DropTarget for Zone::Query");
    let gval: *const glib::gobject_ffi::GValue = value.to_glib_none().0;
    let mut accepted: glib::ffi::gboolean = 0;
    unsafe {
        glib::gobject_ffi::g_signal_emit_by_name(
            target.as_ptr().cast(),
            c"drop".as_ptr(),
            gval,
            10.0_f64,
            10.0_f64,
            &mut accepted,
        );
    }
    assert_ne!(accepted, 0);
}

fn run_type_stack_and_tab_gestures() {
    let (ctx, overlay, seen) = setup_mutable();
    let bar = Bar::new(&ctx);
    let side = Side::new(&ctx);
    let items_ui = Items::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&bar.header);
    let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
    items_ui.root.set_vexpand(true);
    center.append(&items_ui.root);
    center.append(&side.stage);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_position(820);
    paned.set_start_child(Some(&center));
    paned.set_end_child(Some(&side.inspector));
    paned.set_vexpand(true);
    root.append(&paned);
    overlay.set_child(Some(&root));

    let _win = crate::test_window(1200, 760, &overlay);

    // 1. Right-pane Type tab rubberband selection syncs Type stack & focus.
    let t_proj = TagType::from("project");
    let t_status = TagType::from("status");
    side.show_types_tab();
    pump(Duration::from_millis(40));
    side.simulate_type_rubberband_select(&[t_proj.clone(), t_status.clone()]);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Types(types),
            } if types == &[t_proj.clone(), t_status.clone()]
        )),
        "{msgs:?}"
    );

    let mut shelf = StageShelf::default();
    shelf.sync_selected_types(vec![t_proj.clone(), t_status.clone()]);
    let type_stack_id = shelf.temp()[0].id;
    let t_single = TagType::from("album");
    let single_type_id = shelf
        .push_explicit(Staged::single_type(t_single.clone()))
        .unwrap();
    let tag_a = parse_tag("project:selector").unwrap();
    let tag_b = parse_tag("status:todo").unwrap();
    let tag_stack_id = shelf
        .push_explicit(Staged::Tags(vec![tag_a.clone(), tag_b.clone()]))
        .unwrap();
    side.show_stage(&shelf, false);
    pump(Duration::from_millis(40));

    let chips = stage_chip_buttons(&side.stage);
    assert_eq!(chips.len(), 3);
    assert!(chips[2].has_css_class("stack-chip"));
    assert!(chips[2].has_css_class("stage-temp"));
    assert_eq!(
        descendants(chips[2].upcast_ref())
            .into_iter()
            .filter(|w| w.is::<gtk::DrawingArea>())
            .count(),
        1
    );
    assert!(visible_label_texts(chips[2].upcast_ref())
        .iter()
        .any(|t| t == "project: (+1)"));

    // Right-click menus on staged single/stack Type and Tag stacks.
    right_click_widget(chips[0].upcast_ref());
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec!["固定解除", "アイテムとして表示"]
    );
    click_panel_button(&overlay, "アイテムとして表示");
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::SetQuery(q) if q == "type:album")),
        "{msgs:?}"
    );

    right_click_widget(chips[1].upcast_ref());
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec!["固定解除", "アイテムとして表示", "コピー"]
    );
    click_panel_button(&overlay, "アイテムとして表示");
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::SetQuery(q)
                if q == "tag:\"project:selector\" | tag:\"status:todo\""
        )),
        "{msgs:?}"
    );

    right_click_widget(chips[2].upcast_ref());
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec!["固定する", "削除", "アイテムとして表示"]
    );
    click_panel_button(&overlay, "アイテムとして表示");
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::SetQuery(q) if q == "type:project | type:status"
        )),
        "{msgs:?}"
    );
    let _ = (single_type_id, tag_stack_id, type_stack_id);

    // 2. Focus card for Type stack shows actions + "アイテムとして表示".
    let type_items =
        vec![virtual_type_item(&t_proj), virtual_type_item(&t_status)];
    items_ui.show(false, false, &type_items, Some(false), None);
    pump(Duration::from_millis(30));
    let focus = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .unwrap();
    assert!(visible_label_texts(&focus)
        .iter()
        .any(|t| t == "Type スタック (2 件)"));
    let buttons = focus_card_buttons(&items_ui.root);
    button_with_label(&buttons, "選択").emit_clicked();
    button_with_label(&buttons, "& 追加").emit_clicked();
    if buttons
        .iter()
        .any(|b| button_text(b).as_deref() == Some("アイテムとして表示"))
    {
        button_with_label(&buttons, "アイテムとして表示").emit_clicked();
    } else {
        button_with_label(&buttons, "▾").emit_clicked();
        pump(Duration::from_millis(20));
        let more = named_widget(&overlay, "focus-more-actions-menu");
        let more_btns: Vec<gtk::Button> = descendants(&more)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .collect();
        button_with_label(&more_btns, "アイテムとして表示").emit_clicked();
    }
    let member = descendants(&focus)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .find(|b| b.label().as_deref() == Some("project"))
        .expect("member Type button must exist");
    member.emit_clicked();
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| {
        matches!(m, Msg::SetQuery(q) if q == "project:* | status:*")
    }));
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::AppendQuery(op, q)
            if op == "&" && q == "project:* | status:*"
    )));
    assert!(msgs.iter().any(|m| {
        matches!(m, Msg::SetQuery(q) if q == "type:project | type:status")
    }));
    assert!(msgs
        .iter()
        .any(|m| { matches!(m, Msg::FocusType(t) if *t == t_proj) }));

    // 3. Center [TYPE] result cell right-click offers "アイテムとして表示".
    assert!(!ctx.db.items("type:project").unwrap().is_empty());
    let mood = TagType::from("mood");
    assert!(ctx.db.create_type(&mood).unwrap());
    let type_cell_item = ctx.db.find_type_item(&mood).unwrap();
    items_ui.set_items(std::slice::from_ref(&type_cell_item), false);
    items_ui.show(false, false, &[], None, None);
    pump(Duration::from_millis(40));
    let type_card = item_card_widget(&items_ui.root, &type_cell_item);
    let type_cell = type_card.parent().unwrap();
    right_click_widget(&type_cell);
    pump(Duration::from_millis(20));
    click_panel_button(&overlay, "アイテムとして表示");
    let msgs = drain(&seen);
    assert!(msgs
        .iter()
        .any(|m| matches!(m, Msg::SetQuery(q) if q == "type:mood")));

    // 4. Meta wildcards (tag:* / type:*) appear in System, omit
    // "アイテムとして表示", and drag cleanly to QueryBar.
    let tag_star = parse_tag("tag:*").unwrap();
    let type_star = parse_tag("type:*").unwrap();
    side.show_tags_tab();
    side.apply_finder_filter("tag:*");
    pump(Duration::from_millis(20));
    let tag_star_chip = find_tag_chip(&side.inspector, "tag:*");
    right_click_widget(&tag_star_chip);
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec![
            "クエリ入れ替え (↑)",
            "クエリへ & 追加",
            "下ペインへ仮置き",
            "詳細を表示",
            "コピー",
        ]
    );
    ctx.panel.close();

    drain(&seen);
    click_chip(&tag_star_chip);
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Replace,
            target: ChipTarget::Tags(tags),
        } if tags == &[tag_star.clone()]
    )));

    let tag_drag = prepare_drag_value(&tag_star_chip);
    drop_value_on_query_bar(&bar, &tag_drag);

    side.apply_finder_filter("type:*");
    pump(Duration::from_millis(20));
    let type_star_chip = find_tag_chip(&side.inspector, "type:*");
    right_click_widget(&type_star_chip);
    pump(Duration::from_millis(20));
    assert!(!panel_button_labels(&overlay)
        .iter()
        .any(|l| l == "アイテムとして表示"));
    ctx.panel.close();

    let type_drag = prepare_drag_value(&type_star_chip);
    drop_value_on_query_bar(&bar, &type_drag);
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::Dropped(Payload::Tag(t, Origin::Library), Zone::Query)
            if *t == tag_star
    )));
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::Dropped(Payload::Tag(t, Origin::Library), Zone::Query)
            if *t == type_star
    )));
}

#[test]
fn stage_boost_mutes_hover_until_pointer_moves_or_leaves() {
    crate::on_gtk_thread(run_stage_boost_hover_mute);
}

fn run_stage_boost_hover_mute() {
    let (ctx, _overlay, _seen) = setup();
    let side = Side::new(&ctx);
    let _win = crate::test_window(900, 600, &side.stage);

    let mut shelf = StageShelf::default();
    for i in 101..=104 {
        shelf.record_temp(Staged::single_item(
            ItemId::Stored(i),
            format!("f{i}.rs"),
        ));
    }
    let low_id = shelf.temp().last().unwrap().id;
    assert_eq!(shelf.temp().last().unwrap().rank, 7);

    side.show_stage(&shelf, false);
    assert!(side.stage.has_css_class("stage-pane"));
    assert!(!side.stage.has_css_class("stage-hover-muted"));

    let motion = find_motion_controller(side.stage.upcast_ref());
    motion.emit_by_name::<()>("enter", &[&120.0_f64, &16.0_f64]);

    assert_eq!(
        shelf.click_stage(low_id),
        StageClickOutcome::BoostedOnly { new_rank: 13 }
    );
    side.show_stage(&shelf, false);
    assert!(side.stage.has_css_class("stage-hover-muted"));
    let chips = stage_chip_buttons(&side.stage);
    assert!(chips[0].has_css_class("stage-rank-boost"));

    // Synthetic enter and <= 3px jitter keep hover muted.
    motion.emit_by_name::<()>("enter", &[&120.0_f64, &16.0_f64]);
    assert!(side.stage.has_css_class("stage-hover-muted"));
    motion.emit_by_name::<()>("motion", &[&122.0_f64, &17.0_f64]);
    assert!(side.stage.has_css_class("stage-hover-muted"));

    // Real pointer movement (> 3px) clears hover mute.
    motion.emit_by_name::<()>("motion", &[&125.0_f64, &16.0_f64]);
    assert!(!side.stage.has_css_class("stage-hover-muted"));

    // Leaving the stage pane also clears hover mute after a boost.
    assert_eq!(
        shelf.click_stage(low_id),
        StageClickOutcome::BoostedAndOpen { new_rank: 15 }
    );
    side.show_stage(&shelf, false);
    assert!(side.stage.has_css_class("stage-hover-muted"));
    motion.emit_by_name::<()>("leave", &[]);
    assert!(!side.stage.has_css_class("stage-hover-muted"));

    // Cold origin (boost while pointer_pos is None) anchors on enter/motion
    // without unmuting until pointer moves > 3px.
    let second_id = shelf.temp().last().unwrap().id;
    assert_eq!(
        shelf.click_stage(second_id),
        StageClickOutcome::BoostedOnly { new_rank: 13 }
    );
    side.show_stage(&shelf, false);
    assert!(side.stage.has_css_class("stage-hover-muted"));
    motion.emit_by_name::<()>("enter", &[&80.0_f64, &16.0_f64]);
    assert!(side.stage.has_css_class("stage-hover-muted"));
    motion.emit_by_name::<()>("motion", &[&81.0_f64, &16.0_f64]);
    assert!(side.stage.has_css_class("stage-hover-muted"));
    motion.emit_by_name::<()>("motion", &[&85.0_f64, &16.0_f64]);
    assert!(!side.stage.has_css_class("stage-hover-muted"));
}

#[test]
fn focus_dimmer_blocks_background_accepts_drop_and_closes_on_release() {
    crate::on_gtk_thread(run_focus_dimmer_interactions);
}

fn run_focus_dimmer_interactions() {
    use relm4::gtk::glib::translate::ToGlibPtr;

    let (ctx, overlay, seen) = setup();
    let items_ui = Items::new(&ctx);
    overlay.set_child(Some(&items_ui.root));
    let _win = crate::test_window(900, 600, &overlay);

    let stack = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.is::<gtk::Stack>())
        .expect("Items root must contain center gtk::Stack");
    let dimmer = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-dimmer"))
        .expect("Items root must contain .focus-dimmer");
    pump(Duration::from_millis(20));

    // 1. Before focus: center stack accepts targeting and dimmer is hidden.
    assert!(stack.can_target());
    assert!(!dimmer.is_visible());

    // 2. While focused: center stack blocks background targeting, dimmer
    // receives Zone::Center drops, and backdrop closes only on release.
    let main_rs = ctx
        .db
        .items("item_kind:file")
        .unwrap()
        .into_iter()
        .next()
        .expect("seed DB must contain at least one file item");
    items_ui.show(false, false, &[main_rs], Some(false), None);
    pump(Duration::from_millis(30));

    assert!(!stack.can_target());
    assert!(dimmer.is_visible());

    let tag = parse_tag("project:selector").unwrap();
    let provider = crate::ui::dnd::provider(
        Payload::Tag(tag.clone(), Origin::Library),
        &[],
    );
    let payload_type = *provider
        .formats()
        .types()
        .iter()
        .find(|t| t.name() == "SelectorPayload")
        .expect("provider must contain SelectorPayload");
    let value = provider
        .value(payload_type)
        .expect("ContentProvider must return SelectorPayload value");
    let controllers = dimmer.observe_controllers();
    let target = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|obj| obj.downcast::<gtk::DropTarget>().ok())
        .expect("focus-dimmer must have DropTarget for Zone::Center");
    let gval: *const glib::gobject_ffi::GValue = value.to_glib_none().0;
    let mut accepted: glib::ffi::gboolean = 0;
    unsafe {
        glib::gobject_ffi::g_signal_emit_by_name(
            target.as_ptr().cast(),
            c"drop".as_ptr(),
            gval,
            10.0_f64,
            10.0_f64,
            &mut accepted,
        );
    }
    assert_ne!(accepted, 0);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(Payload::Tag(t, Origin::Library), Zone::Center)
                if *t == tag
        )),
        "{msgs:?}"
    );

    let click = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|obj| obj.downcast::<gtk::GestureClick>().ok())
        .expect("focus-dimmer must have GestureClick");
    click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
    let msgs = drain(&seen);
    assert!(
        !msgs.iter().any(|m| matches!(m, Msg::ClickBackground)),
        "pressed alone must not emit ClickBackground: {msgs:?}"
    );
    click.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(m, Msg::ClickBackground)),
        "released on backdrop must emit ClickBackground: {msgs:?}"
    );

    // 3. After closing focus: center stack targeting is restored.
    items_ui.show(false, false, &[], None, None);
    pump(Duration::from_millis(20));
    assert!(stack.can_target());
    assert!(!dimmer.is_visible());
}

#[test]
fn right_pane_query_sync_or_and_not_focus_restore_and_non_mutating_gestures() {
    crate::on_gtk_thread(run_right_pane_query_sync_and_gestures);
}

fn run_right_pane_query_sync_and_gestures() {
    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(25));

    let tag_a = parse_tag("project:selector").unwrap();
    let tag_b = parse_tag("status:todo").unwrap();
    let chip_a = find_tag_chip(&side.inspector, "project:selector");
    let chip_b = find_tag_chip(&side.inspector, "status:todo");
    let is_selected = |w: &gtk::Widget| w.has_css_class("tag-chip-selected");
    let is_and = |w: &gtk::Widget| w.has_css_class("tag-chip-query-and");
    let is_not = |w: &gtk::Widget| w.has_css_class("tag-chip-query-not");

    // 1. Tag tab query role classes: *:* / single / OR / AND / - / :^=.
    side.sync_query_chips(&analyze_query_chips(STAR_QUERY));
    assert!(!is_selected(&chip_a) && !is_and(&chip_a) && !is_not(&chip_a));
    assert!(!is_selected(&chip_b) && !is_and(&chip_b) && !is_not(&chip_b));

    side.sync_query_chips(&analyze_query_chips("project:selector"));
    assert!(is_selected(&chip_a));
    assert!(!is_selected(&chip_b) && !is_and(&chip_b) && !is_not(&chip_b));

    side.sync_query_chips(&analyze_query_chips(
        "project:selector | status:todo",
    ));
    assert!(is_selected(&chip_a) && is_selected(&chip_b));

    side.sync_query_chips(&analyze_query_chips(
        "project:selector & status:todo",
    ));
    assert!(!is_selected(&chip_a) && chip_a.has_css_class("tag-chip"));
    assert!(is_and(&chip_a) && is_and(&chip_b));

    side.sync_query_chips(&analyze_query_chips("status: :^= todo"));
    assert!(!is_selected(&chip_b) && is_not(&chip_b));

    side.sync_query_chips(&analyze_query_chips(
        "project:selector - status:todo",
    ));
    assert!(is_selected(&chip_a) && !is_and(&chip_a) && !is_not(&chip_a));
    assert!(
        !is_selected(&chip_b)
            && chip_b.has_css_class("tag-chip")
            && is_not(&chip_b)
    );
    drain(&seen);

    // 2. Right-click and drag start must NOT emit query changes.
    let is_query_mut = |m: &Msg| {
        matches!(
            m,
            Msg::ApplyChipQuery { .. }
                | Msg::SetQuery(_)
                | Msg::AppendQuery(_, _)
        )
    };
    right_click_widget(&chip_a);
    pump(Duration::from_millis(20));
    ctx.panel.close();
    let _ = prepare_drag_value(&chip_b);
    pump(Duration::from_millis(20));
    let msgs = drain(&seen);
    assert!(!msgs.iter().any(is_query_mut), "{msgs:?}");

    // 3. Clicking a highlighted NOT chip removes it first; clicking again
    // selects single.
    click_chip(&chip_b);
    pump(Duration::from_millis(20));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Not,
                func: None,
                chip: SingleChip::Tag(t),
            } if *t == tag_b
        )),
        "{msgs:?}"
    );
    side.sync_query_chips(&analyze_query_chips("project:selector"));
    click_chip(&chip_b);
    pump(Duration::from_millis(20));
    assert!(is_selected(&chip_b) && !is_not(&chip_b));
    assert!(!is_selected(&chip_a));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t == &[tag_b.clone()]
        )),
        "{msgs:?}"
    );

    // 4. Ctrl+rubberband adds OR selection; Ctrl+click deselects 1st.
    side.simulate_rubberband_select(&[tag_a.clone()]);
    drain(&seen);
    side.simulate_rubberband_add(&[tag_b.clone()]);
    pump(Duration::from_millis(20));
    assert!(is_selected(&chip_a) && is_selected(&chip_b));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t == &[tag_a.clone(), tag_b.clone()]
        )),
        "{msgs:?}"
    );

    side.simulate_tag_click(&tag_a, true);
    pump(Duration::from_millis(20));
    assert!(!is_selected(&chip_a) && is_selected(&chip_b));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t == &[tag_b.clone()]
        )),
        "{msgs:?}"
    );

    side.simulate_tag_click(&tag_b, true);
    pump(Duration::from_millis(20));
    assert!(!side.has_tag_selection());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t.is_empty()
        )),
        "{msgs:?}"
    );

    // Ctrl+click on unselected appends via |; Alt+click appends via &.
    side.simulate_tag_click(&tag_a, true);
    pump(Duration::from_millis(20));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Or,
                target: ChipTarget::Tags(t),
            } if t == &[tag_a.clone()]
        )),
        "{msgs:?}"
    );
    side.simulate_tag_click_mods(
        &tag_b,
        ClickMods {
            alt: true,
            ..Default::default()
        },
    );
    pump(Duration::from_millis(20));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::And,
                target: ChipTarget::Tags(t),
            } if t == &[tag_b.clone()]
        )),
        "{msgs:?}"
    );

    // 5. Focus isolation restores previous query state on focus exit.
    side.sync_query_chips(&analyze_query_chips(
        "project:selector - status:todo",
    ));
    assert!(is_selected(&chip_a) && is_not(&chip_b));
    drain(&seen);

    side.set_focused(true);
    assert!(!side.has_tag_selection());
    assert!(!is_selected(&chip_a) && !is_not(&chip_b));

    click_chip(&chip_b);
    pump(Duration::from_millis(20));
    assert!(is_selected(&chip_b) && !is_selected(&chip_a));
    let msgs = drain(&seen);
    assert!(!msgs.iter().any(is_query_mut), "{msgs:?}");
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::TagSelectionChanged(t) if t == &[tag_b.clone()]
        )),
        "{msgs:?}"
    );

    side.set_focused(false);
    assert!(is_selected(&chip_a) && !is_selected(&chip_b) && is_not(&chip_b));
    let msgs = drain(&seen);
    assert!(!msgs.iter().any(is_query_mut), "{msgs:?}");

    // 6. Type tab query roles.
    side.show_types_tab();
    pump(Duration::from_millis(30));
    let type_chips: Vec<gtk::Label> = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .take(2)
        .collect();
    assert_eq!(type_chips.len(), 2);
    let type_0 = type_chips[0]
        .label()
        .strip_suffix(':')
        .expect("type chip must end with ':'")
        .to_string();
    let type_1 = type_chips[1]
        .label()
        .strip_suffix(':')
        .expect("type chip must end with ':'")
        .to_string();
    let t0_chip: gtk::Widget = type_chips[0].clone().upcast();
    let t1_chip: gtk::Widget = type_chips[1].clone().upcast();

    let or_types_q = format!("{type_0}: | {type_1}:");
    side.sync_query_chips(&analyze_query_chips(&or_types_q));
    assert!(is_selected(&t0_chip) && is_selected(&t1_chip));

    let and_types_q = format!("{type_0}: & {type_1}:");
    side.sync_query_chips(&analyze_query_chips(&and_types_q));
    assert!(!is_selected(&t0_chip) && is_and(&t0_chip));
    assert!(!is_selected(&t1_chip) && is_and(&t1_chip));

    let not_types_q = format!("{type_0}:* - {type_1}:*");
    side.sync_query_chips(&analyze_query_chips(&not_types_q));
    assert!(is_selected(&t0_chip) && !is_not(&t0_chip));
    assert!(!is_selected(&t1_chip) && is_not(&t1_chip));
}

#[test]
fn focus_locks_query_bar_while_keeping_bottom_pane_interactive() {
    crate::on_gtk_thread(run_focus_locks_query_bar);
}

fn run_focus_locks_query_bar() {
    let (ctx, overlay, seen) = setup();
    let bar = Bar::new(&ctx);
    let side = Side::new(&ctx);
    let items_ui = Items::new(&ctx);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&bar.header);
    items_ui.root.set_vexpand(true);
    root.append(&items_ui.root);
    root.append(&side.stage);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(1000, 620, &overlay);

    let mut query = QueryBar::new("project:selector");
    query.raw_mode = true;
    bar.show(&query);

    let mut shelf = StageShelf::default();
    let stage_id = shelf
        .push_explicit(Staged::single_tag(parse_tag("status:todo").unwrap()))
        .unwrap();
    side.show_stage(&shelf, false);

    let frame = descendants(bar.header.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("ttql-input-box"))
        .expect("query bar frame must exist");
    let mode = frame
        .prev_sibling()
        .expect("mode button must precede frame");
    let view_btn = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.widget_name() == "items-view-toggle")
        .expect("view button must exist in center pane");
    let settings_btn = descendants(bar.header.upcast_ref())
        .into_iter()
        .find(|w| w.tooltip_text().as_deref() == Some("メニュー・設定"))
        .expect("settings button must exist");
    let raw = descendants(&frame)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Entry>().ok())
        .expect("raw entry must exist");

    assert!(frame.is_sensitive());
    assert!(mode.is_sensitive());
    assert!(side.stage.is_sensitive());

    raw.grab_focus();
    crate::pump_until(Duration::from_millis(100), || {
        crate::ui::focused_within(&raw)
    });
    assert!(crate::ui::focused_within(&raw));
    ctx.panel
        .open(&frame, 10.0, 10.0, &gtk::Label::new(Some("Cand")));
    assert!(ctx.panel.is_open());

    // Entering focus locks query bar & panel, keeps stage active.
    let item = ctx.db.items("item_kind:file").unwrap()[0].clone();
    bar.set_locked(true);
    bar.show(&query);
    items_ui.show(false, false, &[item], Some(false), None);
    pump(Duration::from_millis(20));

    assert!(!frame.is_sensitive());
    assert!(!mode.is_sensitive());
    assert!(!crate::ui::focused_within(&raw));
    assert!(!ctx.panel.is_open());
    assert!(view_btn.is_sensitive());
    assert!(settings_btn.is_sensitive());
    assert!(side.stage.is_sensitive());

    drain(&seen);
    let chips = stage_chip_buttons(&side.stage);
    assert_eq!(chips.len(), 1);
    chips[0].emit_clicked();
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::StagedClicked(id) if *id == stage_id)),
        "{msgs:?}"
    );

    let blocked = [
        Msg::ReplaceBlock(0, "status:todo".into()),
        Msg::DeleteBlock(0),
        Msg::SelectBlock(0, false),
        Msg::WrapBlocks,
        Msg::ToggleRawMode,
        Msg::UpdateDraft("status:".into()),
        Msg::CommitDraft,
        Msg::Dropped(Payload::Query("status:todo".into()), Zone::Query),
    ];
    for msg in &blocked {
        assert!(blocked_by_focus(msg, true), "must block {msg:?}");
    }
    let allowed = [
        Msg::SetQuery("status:todo".into()),
        Msg::AppendQuery("&".into(), "status:todo".into()),
        Msg::LeftPane(LeftPaneMsg::SelectHistory(1)),
        Msg::UndoQuery,
        Msg::RedoQuery,
        Msg::StagedClicked(stage_id),
        Msg::Dropped(Payload::Query("status:todo".into()), Zone::Center),
        Msg::Dropped(Payload::Query("status:todo".into()), Zone::Stage),
    ];
    for msg in &allowed {
        assert!(!blocked_by_focus(msg, true), "must allow {msg:?}");
    }

    // Leaving focus unlocks query bar frame and mode toggle.
    bar.set_locked(false);
    bar.show(&query);
    assert!(frame.is_sensitive());
    assert!(mode.is_sensitive());
}
