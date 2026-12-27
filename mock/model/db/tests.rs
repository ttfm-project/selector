use std::rc::Rc;

use ttfm::{ItemKind, TagType};

use super::samples::{sample_file_bytes, SharedSampleSlot};
use super::Db;
use crate::model::tags::parse_tag;

#[test]
fn shared_samples_tls_slot_has_no_destructor() {
    assert!(!std::mem::needs_drop::<SharedSampleSlot>());
}

#[test]
#[should_panic(expected = "Db::shared_samples()")]
fn shared_samples_panics_on_mutation() {
    let db = Db::shared_samples();
    let _ = db.create_type(&TagType::from("forbidden_shared"));
}

#[test]
fn with_samples_isolates_copies_and_shared_samples_reuses_instance() {
    let a = Db::with_samples().unwrap();
    let b = Db::with_samples().unwrap();
    let seeded = parse_tag("project:selector").unwrap();
    assert!(a.knows_tag(&seeded));
    assert!(b.knows_tag(&seeded));

    let iso_mood = TagType::from("iso_mood");
    let iso_tag = parse_tag("project:iso_only").unwrap();
    assert!(a.create_type(&iso_mood).unwrap());
    assert!(a.create_tag(&iso_tag).unwrap());
    assert!(a.knows_type(&iso_mood));
    assert!(a.knows_tag(&iso_tag));
    assert!(!b.knows_type(&iso_mood));
    assert!(!b.knows_tag(&iso_tag));

    let s1 = Db::shared_samples();
    let s2 = Db::shared_samples();
    assert!(Rc::ptr_eq(&s1, &s2));
    assert!(s1.knows_tag(&seeded));
}

#[test]
fn find_tag_item_and_find_type_item_return_full_items() {
    let db = Db::with_samples().unwrap();
    let proj = parse_tag("project:selector").unwrap();
    assert!(db.find_tag_item(&proj).is_none());

    let beta = parse_tag("project:beta").unwrap();
    assert!(db.create_tag(&beta).unwrap());
    let found = db.find_tag_item(&beta).unwrap();
    assert_eq!(found.item_kind, ItemKind::Tag);
    assert!(found.id.is_stored());
    assert_eq!(db.tag_rank(&beta), Some(found.rank));

    let missing = parse_tag("project:does_not_exist").unwrap();
    assert!(db.find_tag_item(&missing).is_none());
    assert!(db.tag_rank(&missing).is_none());

    let mood = TagType::from("mood");
    assert!(db.find_type_item(&mood).is_none());
    assert!(db.create_type(&mood).unwrap());
    let found_type = db.find_type_item(&mood).unwrap();
    assert_eq!(found_type.item_kind, ItemKind::Type);
    assert!(found_type.id.is_stored());
}

#[test]
fn sample_file_bytes_produce_valid_png_jpg_and_multiline_text() {
    let png = sample_file_bytes("photos/cat.png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let jpg = sample_file_bytes("photos/sea.jpg");
    assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));
    assert!(jpg.ends_with(&[0xFF, 0xD9]));

    let readme = sample_file_bytes("selector/README.md");
    let text = std::str::from_utf8(&readme).unwrap();
    assert!(text.lines().count() >= 10);
    assert!(text.contains("TTFM Selector"));

    crate::on_gtk_thread(move || {
        use relm4::gtk::prelude::*;
        use relm4::gtk::{gdk, gio};

        let dir = crate::test_support::TempHome::new("sample-img-decode");
        let png_path = dir.join("cat.png");
        let jpg_path = dir.join("sea.jpg");
        std::fs::write(&png_path, png).unwrap();
        std::fs::write(&jpg_path, jpg).unwrap();

        let png_tex = gdk::Texture::from_file(&gio::File::for_path(&png_path))
            .expect("sample PNG must decode");
        assert_eq!((png_tex.width(), png_tex.height()), (128, 96));

        let jpg_tex = gdk::Texture::from_file(&gio::File::for_path(&jpg_path))
            .expect("sample JPEG must decode");
        assert_eq!((jpg_tex.width(), jpg_tex.height()), (128, 96));

        let pano_path = dir.join("panorama.jpg");
        let tower_path = dir.join("tower.jpg");
        std::fs::write(&pano_path, sample_file_bytes("photos/panorama.jpg"))
            .unwrap();
        std::fs::write(&tower_path, sample_file_bytes("photos/tower.jpg"))
            .unwrap();
        let pano_tex =
            gdk::Texture::from_file(&gio::File::for_path(&pano_path))
                .expect("sample panorama JPEG must decode");
        assert_eq!((pano_tex.width(), pano_tex.height()), (4000, 1200));
        let tower_tex =
            gdk::Texture::from_file(&gio::File::for_path(&tower_path))
                .expect("sample tower JPEG must decode");
        assert_eq!((tower_tex.width(), tower_tex.height()), (1200, 4000));
    });
}
