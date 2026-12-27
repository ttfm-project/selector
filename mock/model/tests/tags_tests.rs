#[cfg(test)]
mod partial_type_tests {
    use crate::model::query::partial_type;

    #[test]
    fn text_without_a_label_names_only_a_type() {
        assert_eq!(partial_type("project"), Some("project"));
        assert_eq!(partial_type(" status: "), Some("status"));
        assert_eq!(partial_type(""), Some(""));
    }

    #[test]
    fn text_with_a_label_is_a_whole_operand() {
        assert_eq!(partial_type("project:selector"), None);
        assert_eq!(partial_type("size:>1MB"), None);
    }
}

#[cfg(test)]
mod definable_tag_tests {
    use crate::model::tags::{definable_tag, definable_type};

    #[test]
    fn a_new_lowercased_name_is_a_definable_type() {
        assert_eq!(definable_type(" Mood ").unwrap().to_string(), "mood");
        assert!(definable_type("work_log2").is_ok());
    }

    #[test]
    fn builtin_or_malformed_names_are_not_definable_types() {
        for text in ["", "size", "two words", "a:b", "a*", "9lives"] {
            assert!(definable_type(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_whole_editable_tag_is_definable() {
        let tag = definable_tag("project:beta").unwrap();
        assert_eq!(tag.to_string(), "project:beta");
        assert!(definable_tag("mtime:\"2026-11-14 17:41\"").is_ok());
    }

    #[test]
    fn partial_forbidden_or_pattern_tags_are_not_definable() {
        for text in [
            "project:",
            "project",
            "size:1MB",
            "project:a*",
            "pro*:x",
            "9lives:x",
            "",
        ] {
            assert!(definable_tag(text).is_err(), "{text}");
        }
    }
}
