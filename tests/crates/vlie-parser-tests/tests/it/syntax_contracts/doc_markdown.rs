// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_documentation_comment::markdown::{LineKind, line_kind};

    fn kind(line: &str) -> LineKind {
        line_kind(&line.chars().collect::<Vec<_>>())
    }

    #[test]
    fn a_line_is_classified_by_its_start() {
        assert_eq!(kind("   "), LineKind::Blank);
        assert_eq!(kind("## Title"), LineKind::AtxHeader);
        assert_eq!(kind("#######"), LineKind::Other);
        assert_eq!(kind("---"), LineKind::SetextUnderline);
        assert_eq!(kind("* * *"), LineKind::ThematicBreak);
        assert_eq!(kind("```java"), LineKind::CodeFence);
        assert_eq!(kind("```a`b"), LineKind::Other);
        assert_eq!(kind("~~~ x"), LineKind::CodeFence);
        assert_eq!(kind("- item"), LineKind::BulletedListItem);
        assert_eq!(kind("12. item"), LineKind::OrderedListItem);
        assert_eq!(kind("> quote"), LineKind::BlockQuote);
        assert_eq!(kind("text"), LineKind::Other);
    }
}
