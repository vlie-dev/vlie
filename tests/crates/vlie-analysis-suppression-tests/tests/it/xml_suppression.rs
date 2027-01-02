// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use tracing_subscriber::layer::{Context, SubscriberExt};
use vlie_analysis_suppression::suppression::{
    Suppression, SuppressionSource, is_suppressed, silenced_at, suppressions,
};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::TestDb;

fn xml_suppressions(path: &str, content: &str) -> Arc<[Suppression]> {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at(path, content, Language::Java);
    suppressions(db.db(), file)
}

fn names_of(suppression: &Suppression) -> Vec<&str> {
    suppression.names.iter().map(SmolStr::as_str).collect()
}

fn slice_of<'a>(source: &'a str, suppression: &Suppression) -> &'a str {
    let start = usize::from(suppression.scope.start());
    let end = usize::from(suppression.scope.end());
    &source[start..end]
}

fn offset_of(source: &str, needle: &str) -> TextSize {
    let pos = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing needle {needle:?} in:\n{source}"));
    TextSize::from(pos as u32)
}

#[test]
fn xml_tools_ignore_parses_scopes_and_silences_mapped_id_only() {
    let xml = concat!(
        "<FrameLayout>\n",
        "  <LinearLayout tools:ignore=\"UnknownNullness, UnusedResources\">\n",
        "    <TextView android:id=\"@+id/t\" tools:ignore=\"HardcodedText\" />\n",
        "  </LinearLayout>\n",
        "  <View android:id=\"@+id/outside\" />\n",
        "</FrameLayout>\n",
    );
    let found = xml_suppressions("res/layout/activity_main.xml", xml);
    assert_eq!(found.len(), 2);

    assert_eq!(found[0].source, SuppressionSource::AndroidLint);
    assert_eq!(
        names_of(&found[0]),
        vec!["UnknownNullness", "UnusedResources"]
    );
    assert_eq!(
        slice_of(xml, &found[0]),
        concat!(
            "<LinearLayout tools:ignore=\"UnknownNullness, UnusedResources\">\n",
            "    <TextView android:id=\"@+id/t\" tools:ignore=\"HardcodedText\" />\n",
            "  </LinearLayout>",
        ),
    );

    assert_eq!(found[1].source, SuppressionSource::AndroidLint);
    assert_eq!(names_of(&found[1]), vec!["HardcodedText"]);
    assert_eq!(
        slice_of(xml, &found[1]),
        "<TextView android:id=\"@+id/t\" tools:ignore=\"HardcodedText\" />",
    );

    let inside_linear = offset_of(xml, "<TextView");
    let outside_linear = offset_of(xml, "<View");

    assert!(silenced_at(
        &found,
        DiagnosticKind::KPlatformTypeCoercion,
        inside_linear,
        Severity::Warning,
    ));
    assert!(!silenced_at(
        &found,
        DiagnosticKind::UnusedImport,
        inside_linear,
        Severity::Information,
    ));
    assert!(!silenced_at(
        &found,
        DiagnosticKind::KPlatformTypeCoercion,
        outside_linear,
        Severity::Warning,
    ));
    assert!(!silenced_at(
        &found[1..2],
        DiagnosticKind::KPlatformTypeCoercion,
        inside_linear,
        Severity::Warning,
    ));
}

#[test]
fn xml_tools_ignore_handles_non_ascii_comments_and_cdata_without_panicking() {
    let xml = concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
        "<!-- 日本語コメント <View tools:ignore=\"IgnoredInComment\" /> 🚀 -->\n",
        "<resources>\n",
        "  <![CDATA[🎉 café <TextView tools:ignore=\"IgnoredInCdata\">text</TextView>]]>\n",
        "  <string name=\"greeting\" android:text=\"café 🚀\" tools:ignore=\"UnknownNullness\">日本語</string>\n",
        "</resources>\n",
    );
    let found = xml_suppressions("res/values/strings.xml", xml);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source, SuppressionSource::AndroidLint);
    assert_eq!(names_of(&found[0]), vec!["UnknownNullness"]);
    assert_eq!(
        slice_of(xml, &found[0]),
        "<string name=\"greeting\" android:text=\"café 🚀\" tools:ignore=\"UnknownNullness\">日本語</string>",
    );
}

#[derive(Default)]
struct XmlScanTrace {
    events: AtomicUsize,
    last_text_len: AtomicUsize,
    last_bytes_scanned: AtomicUsize,
    last_tags: AtomicUsize,
    last_suppressions: AtomicUsize,
}

struct XmlScanLayer(Arc<XmlScanTrace>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for XmlScanLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        if event.metadata().target() != "vlie_analysis_suppression::xml" {
            return;
        }
        struct Visitor<'a>(&'a XmlScanTrace);
        impl tracing::field::Visit for Visitor<'_> {
            fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
                let value = usize::try_from(value).expect("usize fits");
                match field.name() {
                    "text_len" => self.0.last_text_len.store(value, Ordering::Relaxed),
                    "bytes_scanned" => self.0.last_bytes_scanned.store(value, Ordering::Relaxed),
                    "tags" => self.0.last_tags.store(value, Ordering::Relaxed),
                    "suppressions" => self.0.last_suppressions.store(value, Ordering::Relaxed),
                    _ => {}
                }
            }
            fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
        }
        event.record(&mut Visitor(&self.0));
        self.0.events.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn unclosed_elements_cover_their_opening_tags_in_linear_time() {
    const COUNT: usize = 5_000;
    const OPEN: &str = r#"<View tools:ignore="MissingId">"#;

    let trace = Arc::new(XmlScanTrace::default());
    let subscriber = tracing_subscriber::registry().with(XmlScanLayer(Arc::clone(&trace)));

    tracing::subscriber::with_default(subscriber, || {
        let executions = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&executions);
        let mut db = TestDb::with_event_hook(move |event| {
            let kind = format!("{:?}", event.kind);
            if kind.starts_with("WillExecute") && kind.contains("suppressions") {
                counter.fetch_add(1, Ordering::Relaxed);
            }
        });

        let xml = OPEN.repeat(COUNT);
        let (file, _) = db.add_file_at("res/layout/unclosed.xml", &xml, Language::Java);
        let found = suppressions(db.db(), file);
        assert_eq!(executions.load(Ordering::Relaxed), 1);
        assert_eq!(trace.events.load(Ordering::Relaxed), 1);
        let text_len = trace.last_text_len.load(Ordering::Relaxed);
        let bytes_scanned = trace.last_bytes_scanned.load(Ordering::Relaxed);
        assert_eq!(text_len, xml.len());
        assert!(
            bytes_scanned > 0 && bytes_scanned <= text_len,
            "expected single-pass scan: bytes_scanned={bytes_scanned} text_len={text_len}",
        );
        assert_eq!(trace.last_tags.load(Ordering::Relaxed), COUNT);
        assert_eq!(trace.last_suppressions.load(Ordering::Relaxed), COUNT);

        let cached = suppressions(db.db(), file);
        assert!(Arc::ptr_eq(&found, &cached));
        assert_eq!(executions.load(Ordering::Relaxed), 1);
        assert_eq!(trace.events.load(Ordering::Relaxed), 1);

        assert_eq!(found.len(), COUNT);
        for (index, suppression) in found.iter().enumerate() {
            assert_eq!(usize::from(suppression.scope.start()), index * OPEN.len());
            assert_eq!(usize::from(suppression.scope.len()), OPEN.len());
            assert_eq!(suppression.source, SuppressionSource::AndroidLint);
            assert_eq!(names_of(suppression), vec!["MissingId"]);
        }

        // Nested stress case: 5,000 unclosed children inside a single closed `<root>`.
        const INNER_COUNT: usize = 5_000;
        const ROOT_OPEN: &str = r#"<root tools:ignore="Outer">"#;
        const INNER_OPEN: &str = r#"<View tools:ignore="Inner">"#;
        const ROOT_CLOSE: &str = "</root>";

        let mut nested_xml = String::with_capacity(
            ROOT_OPEN.len() + INNER_COUNT * INNER_OPEN.len() + ROOT_CLOSE.len(),
        );
        nested_xml.push_str(ROOT_OPEN);
        for _ in 0..INNER_COUNT {
            nested_xml.push_str(INNER_OPEN);
        }
        nested_xml.push_str(ROOT_CLOSE);

        let (nested_file, _) = db.add_file_at(
            "res/layout/nested_unclosed.xml",
            &nested_xml,
            Language::Java,
        );
        let nested_found = suppressions(db.db(), nested_file);
        assert_eq!(executions.load(Ordering::Relaxed), 2);
        assert_eq!(trace.events.load(Ordering::Relaxed), 2);
        let nested_text_len = trace.last_text_len.load(Ordering::Relaxed);
        let nested_bytes_scanned = trace.last_bytes_scanned.load(Ordering::Relaxed);
        assert_eq!(nested_text_len, nested_xml.len());
        assert!(
            nested_bytes_scanned > 0 && nested_bytes_scanned <= nested_text_len,
            "expected single-pass scan: bytes_scanned={nested_bytes_scanned} text_len={nested_text_len}",
        );
        assert_eq!(trace.last_tags.load(Ordering::Relaxed), INNER_COUNT + 2);
        assert_eq!(
            trace.last_suppressions.load(Ordering::Relaxed),
            INNER_COUNT + 1,
        );

        let nested_cached = suppressions(db.db(), nested_file);
        assert!(Arc::ptr_eq(&nested_found, &nested_cached));
        assert_eq!(executions.load(Ordering::Relaxed), 2);
        assert_eq!(trace.events.load(Ordering::Relaxed), 2);

        assert_eq!(nested_found.len(), INNER_COUNT + 1);
        assert_eq!(nested_found[0].source, SuppressionSource::AndroidLint);
        assert_eq!(names_of(&nested_found[0]), vec!["Outer"]);
        assert_eq!(usize::from(nested_found[0].scope.start()), 0);
        assert_eq!(usize::from(nested_found[0].scope.end()), nested_xml.len());

        for (index, suppression) in nested_found[1..].iter().enumerate() {
            assert_eq!(
                usize::from(suppression.scope.start()),
                ROOT_OPEN.len() + index * INNER_OPEN.len(),
            );
            assert_eq!(usize::from(suppression.scope.len()), INNER_OPEN.len());
            assert_eq!(suppression.source, SuppressionSource::AndroidLint);
            assert_eq!(names_of(suppression), vec!["Inner"]);
        }
    });
}

#[test]
fn a_closing_tag_ends_the_innermost_element_of_its_name() {
    let xml = concat!(
        "<LinearLayout tools:ignore=\"Outer\">\n",
        "  <LinearLayout>\n",
        "    <LinearLayout tools:ignore=\"Inner\">\n",
        "      <View/>\n",
        "    </LinearLayout>\n",
        "  </LinearLayout>\n",
        "  <TextView/>\n",
        "</LinearLayout>\n",
    );
    let found = xml_suppressions("res/layout/nested.xml", xml);
    assert_eq!(found.len(), 2);

    assert_eq!(names_of(&found[0]), vec!["Outer"]);
    assert_eq!(slice_of(xml, &found[0]), xml.trim_end_matches('\n'));

    assert_eq!(names_of(&found[1]), vec!["Inner"]);
    assert_eq!(
        slice_of(xml, &found[1]),
        "<LinearLayout tools:ignore=\"Inner\">\n      <View/>\n    </LinearLayout>",
    );
}

#[test]
fn extension_dispatch_is_case_insensitive_and_ignores_non_xml_paths() {
    let xml = "<View tools:ignore=\"UnknownNullness\" />";

    for path in [
        "res/layout/main.xml",
        "res/layout/MAIN.XML",
        "res/layout/Main.Xml",
        "res/values/strings.xMl",
    ] {
        let found = xml_suppressions(path, xml);
        assert_eq!(found.len(), 1, "expected XML dispatch for {path}");
        assert_eq!(found[0].source, SuppressionSource::AndroidLint);
        assert_eq!(names_of(&found[0]), vec!["UnknownNullness"]);
    }

    for path in [
        "xml",
        "res/layout/main.txt",
        "res/layout/main.xml.bak",
        "res/xml",
        "src/Main.java",
        "src/Main.kt",
    ] {
        let mut db = TestDb::new();
        let lang = if path.ends_with(".kt") {
            Language::Kotlin
        } else {
            Language::Java
        };
        let (file, _) = db.add_file_at(path, xml, lang);
        let found = suppressions(db.db(), file);
        assert!(
            found.is_empty(),
            "non-XML path {path} must not trigger XML tools:ignore scanner: {found:?}",
        );
    }
}

#[test]
fn xml_attribute_quoting_whitespace_and_gt_inside_quotes() {
    let xml = concat!(
        "<root>\n",
        "  <A tools:ignore='SingleOne, SingleTwo'/>\n",
        "  <B tools:ignore = \"SpacedEq\" />\n",
        "  <C tools:ignore\t=\n'MultilineEq'/>\n",
        "  <TextView android:text=\"a > b\" tools:ignore=\"GtInDouble\" android:hint='c > d'>body</TextView>\n",
        "  <EditText android:text=\"it's > ok\" android:hint='say \"hi >\"' tools:ignore=\"MixedQuotes\"/>\n",
        "</root>\n",
    );
    let found = xml_suppressions("res/layout/quotes.xml", xml);
    assert_eq!(found.len(), 5);

    assert_eq!(names_of(&found[0]), vec!["SingleOne", "SingleTwo"]);
    assert_eq!(
        slice_of(xml, &found[0]),
        "<A tools:ignore='SingleOne, SingleTwo'/>",
    );

    assert_eq!(names_of(&found[1]), vec!["SpacedEq"]);
    assert_eq!(
        slice_of(xml, &found[1]),
        "<B tools:ignore = \"SpacedEq\" />",
    );

    assert_eq!(names_of(&found[2]), vec!["MultilineEq"]);
    assert_eq!(
        slice_of(xml, &found[2]),
        "<C tools:ignore\t=\n'MultilineEq'/>",
    );

    assert_eq!(names_of(&found[3]), vec!["GtInDouble"]);
    assert_eq!(
        slice_of(xml, &found[3]),
        "<TextView android:text=\"a > b\" tools:ignore=\"GtInDouble\" android:hint='c > d'>body</TextView>",
    );

    assert_eq!(names_of(&found[4]), vec!["MixedQuotes"]);
    assert_eq!(
        slice_of(xml, &found[4]),
        "<EditText android:text=\"it's > ok\" android:hint='say \"hi >\"' tools:ignore=\"MixedQuotes\"/>",
    );
}

#[test]
fn xml_comma_list_normalization_empty_values_and_multiple_tools_attributes() {
    let xml = concat!(
        "<root>\n",
        "  <A tools:ignore=\" , Id1 , , \t Id2 \n , \"/>\n",
        "  <B tools:ignore=\"\"/>\n",
        "  <C tools:ignore=\"   \"/>\n",
        "  <D tools:ignore=\" , , \"/>\n",
        "  <E tools:context=\".Main\" tools:ignoreCase=\"Wrong\" tools:text=\"hi\" tools:ignore=\"RealId\"/>\n",
        "  <F tools:ignore=\"First\" tools:ignore=\"Second\"/>\n",
        "  <G tools:ignore=\"\" tools:ignore=\"Fallback\"/>\n",
        "</root>\n",
    );
    let found = xml_suppressions("res/layout/lists.xml", xml);
    assert_eq!(found.len(), 4);

    assert_eq!(names_of(&found[0]), vec!["Id1", "Id2"]);
    assert!(slice_of(xml, &found[0]).starts_with("<A "));

    assert_eq!(names_of(&found[1]), vec!["RealId"]);
    assert!(slice_of(xml, &found[1]).starts_with("<E "));

    assert_eq!(names_of(&found[2]), vec!["First"]);
    assert!(slice_of(xml, &found[2]).starts_with("<F "));

    assert_eq!(names_of(&found[3]), vec!["Fallback"]);
    assert!(slice_of(xml, &found[3]).starts_with("<G "));
}

#[test]
fn xml_self_closing_unmatched_closing_and_mixed_nesting() {
    let xml = concat!(
        "</StrayBefore>\n",
        "<Box tools:ignore=\"Outer\">\n",
        "  <Box tools:ignore=\"SelfNoSpace\"/>\n",
        "  <Box tools:ignore=\"SelfWithSpace\" />\n",
        "  </UnmatchedMiddle>\n",
        "  <Tail/>\n",
        "</Box>\n",
        "</StrayAfter>\n",
    );
    let found = xml_suppressions("res/layout/self_closing.xml", xml);
    assert_eq!(found.len(), 3);

    assert_eq!(names_of(&found[0]), vec!["Outer"]);
    assert!(slice_of(xml, &found[0]).starts_with("<Box tools:ignore=\"Outer\">"));
    assert!(slice_of(xml, &found[0]).ends_with("</Box>"));
    assert!(slice_of(xml, &found[0]).contains("<Tail/>"));

    assert_eq!(names_of(&found[1]), vec!["SelfNoSpace"]);
    assert_eq!(
        slice_of(xml, &found[1]),
        "<Box tools:ignore=\"SelfNoSpace\"/>",
    );

    assert_eq!(names_of(&found[2]), vec!["SelfWithSpace"]);
    assert_eq!(
        slice_of(xml, &found[2]),
        "<Box tools:ignore=\"SelfWithSpace\" />",
    );

    let interleaved = "<A tools:ignore=\"A1\"><B tools:ignore=\"B1\">mid</A>end</B>";
    let inter_found = xml_suppressions("res/layout/interleaved.xml", interleaved);
    assert_eq!(inter_found.len(), 2);
    assert_eq!(
        slice_of(interleaved, &inter_found[0]),
        "<A tools:ignore=\"A1\"><B tools:ignore=\"B1\">mid</A>",
    );
    assert_eq!(
        slice_of(interleaved, &inter_found[1]),
        "<B tools:ignore=\"B1\">mid</A>end</B>",
    );
}

#[test]
fn xml_declarations_doctype_unclosed_constructs_and_malformed_markup() {
    let valid_with_prolog = concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
        "<!DOCTYPE resources>\n",
        "<resources>\n",
        "  < 5 <> < !\n",
        "  <a disabled tools:ignore=\"AfterValueless\"/>\n",
        "  <b foo=bar tools:ignore=\"AfterUnquoted\"/>\n",
        "  <androidx.constraintlayout.widget.ConstraintLayout tools:ignore=\"DottedName\">\n",
        "    <my-custom_view:v1 tools:ignore=\"PunctuatedName\">x</my-custom_view:v1 >\n",
        "  </androidx.constraintlayout.widget.ConstraintLayout>\n",
        "</resources>\n",
    );
    let found = xml_suppressions("res/layout/prolog.xml", valid_with_prolog);
    assert_eq!(found.len(), 4);
    assert_eq!(names_of(&found[0]), vec!["AfterValueless"]);
    assert_eq!(names_of(&found[1]), vec!["AfterUnquoted"]);
    assert_eq!(names_of(&found[2]), vec!["DottedName"]);
    assert!(
        slice_of(valid_with_prolog, &found[2])
            .ends_with("</androidx.constraintlayout.widget.ConstraintLayout>"),
    );
    assert_eq!(names_of(&found[3]), vec!["PunctuatedName"]);
    assert_eq!(
        slice_of(valid_with_prolog, &found[3]),
        "<my-custom_view:v1 tools:ignore=\"PunctuatedName\">x</my-custom_view:v1 >",
    );

    let unclosed_comment = "<ok tools:ignore=\"Kept\"/><!-- <bad tools:ignore=\"Never\"/>";
    let comment_found = xml_suppressions("res/layout/unclosed_comment.xml", unclosed_comment);
    assert_eq!(comment_found.len(), 1);
    assert_eq!(names_of(&comment_found[0]), vec!["Kept"]);

    let unclosed_cdata = "<ok tools:ignore=\"Kept\"/><![CDATA[<bad tools:ignore=\"Never\"/>";
    let cdata_found = xml_suppressions("res/layout/unclosed_cdata.xml", unclosed_cdata);
    assert_eq!(cdata_found.len(), 1);
    assert_eq!(names_of(&cdata_found[0]), vec!["Kept"]);

    let unclosed_tag = "<ok tools:ignore=\"Kept\"/><bad tools:ignore=\"Never\"";
    let tag_found = xml_suppressions("res/layout/unclosed_tag.xml", unclosed_tag);
    assert_eq!(tag_found.len(), 1);
    assert_eq!(names_of(&tag_found[0]), vec!["Kept"]);

    let unclosed_quote = "<ok tools:ignore=\"Kept\"/><bad tools:ignore=\"Unterminated>";
    let quote_found = xml_suppressions("res/layout/unclosed_quote.xml", unclosed_quote);
    assert_eq!(quote_found.len(), 1);
    assert_eq!(names_of(&quote_found[0]), vec!["Kept"]);

    let orphan_quote = "<ok \"stray\" tools:ignore=\"AfterOrphan\"/>";
    let orphan_found = xml_suppressions("res/layout/orphan.xml", orphan_quote);
    assert_eq!(orphan_found.len(), 1);
    assert_eq!(names_of(&orphan_found[0]), vec!["AfterOrphan"]);
}

#[test]
fn xml_comments_and_cdata_cannot_prematurely_close_enclosing_elements() {
    let xml = concat!(
        "<!----><a android:text=\"<!-- not a comment\" tools:ignore=\"AttrComment\"/>\n",
        "<![CDATA[]]><b tools:ignore=\"AfterEmptyCdata\"/>\n",
        "<Panel tools:ignore=\"Outer\">\n",
        "  <!-- </Panel> <Fake tools:ignore=\"Hidden1\"/> -->\n",
        "  <![CDATA[ </Panel> <Fake tools:ignore=\"Hidden2\"/> ]]>\n",
        "  <RealChild/>\n",
        "</Panel>\n",
    );
    let found = xml_suppressions("res/layout/comments_inside.xml", xml);
    assert_eq!(found.len(), 3);
    assert_eq!(names_of(&found[0]), vec!["AttrComment"]);
    assert_eq!(names_of(&found[1]), vec!["AfterEmptyCdata"]);
    assert_eq!(names_of(&found[2]), vec!["Outer"]);
    assert!(slice_of(xml, &found[2]).contains("<RealChild/>"));
    assert!(slice_of(xml, &found[2]).ends_with("</Panel>"));
}

#[test]
fn xml_scope_boundaries_vlie_codes_and_suppression_offset_redirection() {
    let xml = concat!(
        "<root>\n",
        "  <Outer tools:ignore=\"UnknownNullness\">\n",
        "    <Inner tools:ignore=\"J50001\">body</Inner>\n",
        "  </Outer>\n",
        "  <After/>\n",
        "</root>\n",
    );
    let found = xml_suppressions("res/layout/bounds.xml", xml);
    assert_eq!(found.len(), 2);

    let outer = &found[0];
    let inner = &found[1];

    // Exact half-open bounds on `<Outer ...>...</Outer>`.
    assert!(!silenced_at(
        &found,
        DiagnosticKind::KPlatformTypeCoercion,
        outer.scope.start() - TextSize::from(1),
        Severity::Warning,
    ));
    assert!(silenced_at(
        &found,
        DiagnosticKind::KPlatformTypeCoercion,
        outer.scope.start(),
        Severity::Warning,
    ));
    assert!(silenced_at(
        &found,
        DiagnosticKind::KPlatformTypeCoercion,
        outer.scope.end() - TextSize::from(1),
        Severity::Warning,
    ));
    assert!(!silenced_at(
        &found,
        DiagnosticKind::KPlatformTypeCoercion,
        outer.scope.end(),
        Severity::Warning,
    ));

    // Inside `<Inner>`, both outer's Android Lint ID and inner's Vlie code apply.
    let inside_inner = offset_of(xml, "body");
    assert!(silenced_at(
        &found,
        DiagnosticKind::KPlatformTypeCoercion,
        inside_inner,
        Severity::Warning,
    ));
    assert!(silenced_at(
        &found,
        DiagnosticKind::UnusedImport,
        inside_inner,
        Severity::Information,
    ));

    // `is_suppressed` follows `Diagnostic::with_suppression_at` into `<Inner>`.
    let after_pos = offset_of(xml, "<After/>");
    let diag_outside = Diagnostic::new(
        DiagnosticKind::UnusedImport,
        TextRange::new(after_pos, after_pos + TextSize::from(8)),
    );
    assert!(!is_suppressed(&found, &diag_outside, Severity::Information));
    let diag_redirected = diag_outside.with_suppression_at(inner.scope.start());
    assert!(is_suppressed(
        &found,
        &diag_redirected,
        Severity::Information,
    ));
}

#[test]
fn xml_empty_plain_and_deeply_nested_alternating_elements() {
    assert!(xml_suppressions("res/layout/empty.xml", "").is_empty());
    assert!(xml_suppressions("res/layout/blank.xml", "   \n\t\r\n  ").is_empty());
    assert!(xml_suppressions("res/layout/plain.xml", "<root><child a=\"1\"/></root>").is_empty());

    const LEVELS: usize = 40;
    let mut xml = String::new();
    for level in 0..LEVELS {
        if level % 2 == 0 {
            xml.push_str(&format!("<node tools:ignore=\"L{level}\">"));
        } else {
            xml.push_str("<node>");
        }
    }
    xml.push_str("leaf");
    for _ in 0..LEVELS {
        xml.push_str("</node>");
    }

    let found = xml_suppressions("res/layout/deep.xml", &xml);
    assert_eq!(found.len(), LEVELS / 2);
    for (idx, suppression) in found.iter().enumerate() {
        let level = idx * 2;
        assert_eq!(names_of(suppression), vec![format!("L{level}")]);
        let slice = slice_of(&xml, suppression);
        assert!(slice.starts_with(&format!("<node tools:ignore=\"L{level}\">")));
        assert!(slice.ends_with("</node>"));
        assert!(slice.contains("leaf"));
        if idx > 0 {
            assert!(suppression.scope.start() > found[idx - 1].scope.start());
            assert!(suppression.scope.end() < found[idx - 1].scope.end());
        }
    }
}
