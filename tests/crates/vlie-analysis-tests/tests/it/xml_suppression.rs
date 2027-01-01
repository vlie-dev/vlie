// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use vlie_diagnostics::DiagnosticKind;

    use std::sync::Arc;
    use vlie_analysis_suppression::suppression::{
        Suppression, SuppressionSource, is_suppressed, suppressions,
    };
    use vlie_core::Language;
    use vlie_salsa::TestDb;

    fn tools_ignore(text: &str) -> Arc<[Suppression]> {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("layout.xml", text, Language::Unknown);
        suppressions(db.db(), file)
    }

    #[test]
    fn xml_tools_ignore_parses_scopes_and_silences_mapped_id_only() {
        let xml = r#"<LinearLayout xmlns:tools="http://schemas.android.com/tools" tools:ignore="IdOne, UnknownNullness">
    <LinearLayout>
        <TextView android:id="@+id/inner" />
    </LinearLayout>
    <ImageView tools:ignore='K46001' />
</LinearLayout>
<View android:id="@+id/outside" />
"#;
        let supps = tools_ignore(xml);
        assert_eq!(supps.len(), 2);
        assert_eq!(supps[0].source, SuppressionSource::AndroidLint);
        assert_eq!(supps[0].names.as_ref(), &["IdOne", "UnknownNullness"]);
        assert_eq!(supps[1].source, SuppressionSource::AndroidLint);
        assert_eq!(supps[1].names.as_ref(), &["K46001"]);

        let inner_offset = xml.find("inner").unwrap() as u32;
        let outside_offset = xml.find("outside").unwrap() as u32;
        let inner_range = rowan::TextRange::new(inner_offset.into(), (inner_offset + 5).into());
        let outside_range =
            rowan::TextRange::new(outside_offset.into(), (outside_offset + 7).into());

        let mapped_inside =
            vlie_diagnostics::Diagnostic::new(DiagnosticKind::KPlatformTypeCoercion, inner_range);
        let mapped_outside =
            vlie_diagnostics::Diagnostic::new(DiagnosticKind::KPlatformTypeCoercion, outside_range);
        let unrelated_inside =
            vlie_diagnostics::Diagnostic::new(DiagnosticKind::KDivisionByZero, inner_range);

        assert!(is_suppressed(
            &supps,
            &mapped_inside,
            vlie_diagnostics::Severity::Warning
        ));
        assert!(!is_suppressed(
            &supps,
            &mapped_outside,
            vlie_diagnostics::Severity::Warning
        ));
        assert!(!is_suppressed(
            &supps,
            &unrelated_inside,
            vlie_diagnostics::Severity::Warning
        ));
    }

    #[test]
    fn xml_tools_ignore_handles_non_ascii_comments_and_cdata_without_panicking() {
        let xml = concat!(
            "<!-- café comment -->\n",
            "<a>café 🎉</a>\n",
            "<LinearLayout tools:ignore=\"UnknownNullness\">\n",
            "    <!-- résumé -->\n",
            "    <TextView text=\"café 🎉\"><![CDATA[naïve <LinearLayout> text]]></TextView>\n",
            "</LinearLayout>\n",
            "<View text=\"outside café\" />\n",
        );
        let supps = tools_ignore(xml);
        assert_eq!(supps.len(), 1);
        assert_eq!(supps[0].names.as_ref(), &["UnknownNullness"]);
        let inside = xml.find("TextView").unwrap() as u32;
        let outside = xml.find("outside").unwrap() as u32;
        assert!(supps[0].scope.contains(inside.into()));
        assert!(!supps[0].scope.contains(outside.into()));
    }

    /// Elements that nothing closes, nested to any depth, are read in one
    /// pass: each covers its own opening tag.
    #[test]
    fn unclosed_elements_cover_their_opening_tags_in_linear_time() {
        const OPEN: &str = "<a tools:ignore=\"X\">";
        const DEPTH: usize = 20_000;
        let xml = OPEN.repeat(DEPTH);
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("layout.xml", &xml, Language::Unknown);
        let started = std::time::Instant::now();
        let found = suppressions(db.db(), file);
        assert_eq!(found.len(), DEPTH);
        assert!(
            found
                .iter()
                .all(|s| usize::from(s.scope.len()) == OPEN.len())
        );
        // A scan to the end of the text for each element takes minutes.
        assert!(started.elapsed() < std::time::Duration::from_secs(30));
    }

    /// A nested element of the same name closes itself, not the outer one.
    #[test]
    fn a_closing_tag_ends_the_innermost_element_of_its_name() {
        let xml = r#"<a tools:ignore="X"><a tools:ignore="Y"><b></a><a/></a><a/>"#;
        let covered: Vec<&str> = tools_ignore(xml)
            .iter()
            .map(|s| &xml[usize::from(s.scope.start())..usize::from(s.scope.end())])
            .collect();
        assert_eq!(
            covered,
            [
                r#"<a tools:ignore="X"><a tools:ignore="Y"><b></a><a/></a>"#,
                r#"<a tools:ignore="Y"><b></a>"#,
            ]
        );
    }
}
