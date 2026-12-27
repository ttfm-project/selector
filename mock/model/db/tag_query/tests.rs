use std::collections::VecDeque;

use super::{
    active_window_len, advance_stream_after_pop, partition_broad_match_tags,
    seeded_shuffle, SourceMatch, SourceStream, TagFilter, TagSource,
    RANDOM_MIX_WINDOW,
};
use crate::model::tags::parse_tag;

fn test_stream(label: &str, buffered: usize, exhausted: bool) -> SourceStream {
    let queue = (0..buffered)
        .map(|i| parse_tag(&format!("{label}:v{i}")).unwrap())
        .collect::<VecDeque<_>>();
    SourceStream {
        source: TagSource::Dictionary {
            query: label.to_string(),
            mode: SourceMatch::All,
        },
        offset: 0,
        exhausted,
        buffered: queue,
    }
}

fn stream_name(s: &SourceStream) -> &str {
    s.source.query().unwrap_or("")
}

#[test]
fn active_window_len_caps_random_streams_and_keeps_linear_one() {
    assert_eq!(active_window_len(0, true), 0);
    assert_eq!(active_window_len(2, true), 2);
    assert_eq!(active_window_len(10, true), RANDOM_MIX_WINDOW);
    assert_eq!(active_window_len(0, false), 0);
    assert_eq!(active_window_len(10, false), 1);
}

#[test]
fn advance_stream_after_pop_rotates_and_removes_appropriately() {
    let mut streams = vec![
        test_stream("s0", 1, false),
        test_stream("s1", 0, false),
        test_stream("s2", 0, true),
        test_stream("s3", 2, false),
        test_stream("s4", 2, false),
        test_stream("s5", 2, false),
    ];
    let mut rr = 0;
    advance_stream_after_pop(&mut streams, 0, &mut rr, true);
    assert_eq!(rr, 1);
    assert_eq!(stream_name(&streams[0]), "s0");

    advance_stream_after_pop(&mut streams, 1, &mut rr, true);
    assert_eq!(rr, 1);
    assert_eq!(stream_name(&streams.last().unwrap()), "s1");

    advance_stream_after_pop(&mut streams, 1, &mut rr, true);
    assert_eq!(streams.len(), 5);
    assert_eq!(rr, 1);
    assert!(!streams.iter().any(|s| stream_name(s) == "s2"));

    advance_stream_after_pop(&mut streams, 1, &mut rr, false);
    assert_eq!(streams.len(), 5);
    assert_eq!(rr, 1);
}

#[test]
fn partition_broad_match_tags_shuffles_extra_attrs_equally_when_random() {
    let loaded = vec![
        parse_tag("item_id:1").unwrap(),
        parse_tag("rank:0").unwrap(),
        parse_tag("extension:rs").unwrap(),
        parse_tag("filename:main.rs").unwrap(),
    ];
    let filter = TagFilter::default();

    let linear = partition_broad_match_tags(&loaded, &filter, None);
    assert_eq!(linear, loaded);

    let extra = [loaded[0].to_string(), loaded[1].to_string()];
    let mut saw_extra_in_front = false;
    for seed in 1..=30 {
        let random = partition_broad_match_tags(&loaded, &filter, Some(seed));
        assert_eq!(random.len(), 4);
        if extra.contains(&random[0].to_string()) {
            saw_extra_in_front = true;
            break;
        }
    }
    assert!(
        saw_extra_in_front,
        "extra attrs must shuffle equally with other tags"
    );
}

#[test]
fn seeded_shuffle_is_deterministic_and_preserves_elements() {
    let orig: Vec<i32> = (0..16).collect();
    let mut a = orig.clone();
    let mut b = orig.clone();
    let mut c = orig.clone();

    seeded_shuffle(&mut a, 42);
    seeded_shuffle(&mut b, 42);
    seeded_shuffle(&mut c, 99);

    assert_eq!(a, b);
    assert_ne!(a, orig);
    assert_ne!(a, c);
    a.sort();
    assert_eq!(a, orig);
}
