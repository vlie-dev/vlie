// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_declaration_rendering::{
    Destination, documentation_targets::document_link_destination,
};
use vlie_salsa::TestDb;

fn range(text: &str, needle: &str) -> TextRange {
    let start = text.find(needle).unwrap();
    TextRange::new(
        TextSize::try_from(start).unwrap(),
        TextSize::try_from(start + needle.len()).unwrap(),
    )
}

#[test]
fn documentation_destinations_require_an_exact_reference_range() {
    for (language, text) in [
        (
            Language::Java,
            "/** {@link Target} {@link Missing} */ class Target {}",
        ),
        (Language::Kotlin, "/** [Target] [Missing] */ class Target"),
    ] {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_lang(text, language);
        db.seal_workspace();
        let link = range(text, "Target");
        let Some(Destination::Workspace(target)) = document_link_destination(db.db(), file, link)
        else {
            panic!("missing destination for {text}");
        };
        assert_eq!(target.file, id);
        assert_eq!(
            usize::from(target.focus_range.start()),
            text.rfind("Target").unwrap()
        );
        assert_eq!(&text[target.focus_range], "Target");
        for wrong in [
            range(text, "Missing"),
            range(text, "Targ"),
            TextRange::empty(link.start()),
            TextRange::empty(TextSize::from(1_000)),
        ] {
            assert!(
                document_link_destination(db.db(), file, wrong).is_none(),
                "{text} {wrong:?}"
            );
        }
    }
}

#[test]
fn kotlin_hover_and_document_links_agree_on_complete_references() {
    use vlie_ide_declaration_rendering::hover_linked;

    let source = "class `Odd Name`\nclass K { fun pick(value: Int) {}\nfun pick(value: String) {} }\n/** [`Odd Name`] [K#pick(Int)] [K#pick(String)] */\nclass Reader";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(source);
    db.seal_workspace();
    let destinations = ["`Odd Name`", "K#pick(Int)", "K#pick(String)"].map(|reference| {
        let needle = format!("[{reference}]");
        let start = source.find(&needle).unwrap() + 1;
        let range = TextRange::new(
            TextSize::try_from(start).unwrap(),
            TextSize::try_from(start + reference.len()).unwrap(),
        );
        let Some(Destination::Workspace(target)) = document_link_destination(db.db(), file, range)
        else {
            panic!("missing target for {reference}");
        };
        assert_eq!(target.file, id);
        target.focus_range.start()
    });
    assert_ne!(destinations[1], destinations[2]);
    let uri = |destination: &Destination| match destination {
        Destination::Workspace(target) => {
            Some(format!("to:{}", u32::from(target.focus_range.start())))
        }
        _ => None,
    };
    let offset = TextSize::try_from(source.rfind("Reader").unwrap() + 1).unwrap();
    let hover = hover_linked(db.db(), file, offset, Some(&uri)).unwrap();
    for destination in destinations {
        assert!(
            hover
                .markdown
                .contains(&format!("](to:{})", u32::from(destination))),
            "{}",
            hover.markdown
        );
    }
}

#[test]
fn kotlin_labeled_hover_links_keep_the_author_label_and_external_links() {
    use vlie_ide_declaration_rendering::hover_linked;

    let source = "class Target\n/** See [the target][Target], [external](https://example.test), [missing][Missing], and [Target]. */\nclass Reader";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(source);
    db.seal_workspace();
    let start = source.find("[Target]").unwrap() + 1;
    let reference_range = TextRange::at(TextSize::try_from(start).unwrap(), TextSize::of("Target"));
    let Some(Destination::Workspace(target)) =
        document_link_destination(db.db(), file, reference_range)
    else {
        panic!("missing labeled link target");
    };
    assert_eq!(target.file, id);
    assert_eq!(target.focus_range, range(source, "Target"));
    let uri = |destination: &Destination| match destination {
        Destination::Workspace(target) => Some(format!("to:{}", &source[target.focus_range])),
        _ => None,
    };
    let offset = TextSize::try_from(source.rfind("Reader").unwrap() + 1).unwrap();
    let hover = hover_linked(db.db(), file, offset, Some(&uri)).unwrap();
    assert!(hover.markdown.ends_with("See [the target](to:Target), [external](https://example.test), [missing][Missing], and [`Target`](to:Target)."), "{}", hover.markdown);
}
