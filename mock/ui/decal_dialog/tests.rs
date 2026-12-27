use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::types::{ItemId, SType};
use ttfm::TypedTag;

use super::decal::{
    build_decal_modal_form, format_group_label, group_decal_entries,
};
use super::DecalSide;
use crate::model::decal::{DecalEntry, DecalEntryKind};
use crate::ui::overlay::Modal;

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
        let from = DecalSide::single_icon("a.txt", "text-x-generic-symbolic");
        let to = DecalSide::single_icon("b.txt", "text-x-generic-symbolic");
        let form = build_decal_modal_form(&from, &to, &entries, &modal);
        assert!(!form.is_submittable());
        assert!(form.effective_query().is_err());

        let all = crate::widget_descendants(form.root.upcast_ref());
        assert!(!all.iter().any(|w| w.widget_name() == "decal-special-sep"));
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
fn dir_drop_modal_form_has_no_strong_reference_cycle() {
    use std::path::PathBuf;

    use super::dir_drop::build_dir_drop_modal_form;
    use crate::model::dir_drop::DirDropAnalysis;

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
            let form = build_dir_drop_modal_form(
                make_sides,
                &analysis,
                decal_entries,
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
