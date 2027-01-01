// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Folding ranges from the green syntax tree (REQ-8802).

use rowan::{TextRange, TextSize};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use crate::document::SyntaxDocument;

/// What a folding range folds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FoldKind {
    /// A comment.
    Comment,
    /// The imports.
    Imports,
    /// A block, a class body, a `switch` or `when` body or a lambda: code
    /// with no kind of its own in the protocol, whose `region` kind means a
    /// `#region` marker.
    Block,
}

/// One folding range, by byte offsets.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FoldingRange {
    /// What it folds.
    pub kind: FoldKind,
    /// The folded text.
    pub range: TextRange,
}

/// The folding ranges of `file`: its multi-line blocks and class bodies,
/// its import group, and its multi-line comments and runs of line comments
/// (REQ-8802).
pub fn folding_ranges(db: &dyn Db, document: &SyntaxDocument) -> Vec<FoldingRange> {
    let root = document.root(db);
    let text = document.text(db);
    green_folding_ranges(root.green(), &text)
}

/// One unfinished green node. Its significant-token range is accumulated
/// from the node's direct tokens and finished children.
struct FoldFrame<'a> {
    children: rowan::Children<'a>,
    kind: SyntaxKind,
    start: TextSize,
    significant: Option<TextRange>,
    when_brace: Option<TextSize>,
}

impl<'a> FoldFrame<'a> {
    fn new(node: &'a rowan::GreenNodeData, start: TextSize) -> Self {
        use rowan::Language as _;
        Self {
            children: node.children(),
            kind: vlie_parse_queries::VlieLang::kind_from_raw(node.kind()),
            start,
            significant: None,
            when_brace: None,
        }
    }

    fn include(&mut self, range: TextRange) {
        self.significant = Some(
            self.significant
                .map_or(range, |previous| previous.cover(range)),
        );
    }

    fn block(&self, parent: Option<SyntaxKind>, trimmed: TextRange) -> Option<TextRange> {
        match self.kind {
            // A lambda's statements sit in a block without its braces.
            SyntaxKind::KT_BLOCK if parent == Some(SyntaxKind::KT_LAMBDA_EXPR) => None,
            SyntaxKind::BLOCK
            | SyntaxKind::KT_BLOCK
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::ENUM_BODY
            | SyntaxKind::KT_CLASS_BODY
            | SyntaxKind::SWITCH_BODY
            | SyntaxKind::KT_LAMBDA_EXPR => Some(trimmed),
            SyntaxKind::KT_WHEN_EXPR => Some(TextRange::new(self.when_brace?, trimmed.end())),
            _ => None,
        }
    }
}

/// Walk the green tree once, reading the text of each token in source order.
/// The stack computes a node's trimmed bounds on exit without walking its
/// descendants again or constructing a red node for each token.
fn green_folding_ranges(root: &rowan::GreenNodeData, text: &str) -> Vec<FoldingRange> {
    use rowan::{Language as _, NodeOrToken};

    let mut folds = Vec::new();
    let mut frames = vec![FoldFrame::new(root, TextSize::from(0))];
    let mut offset = TextSize::from(0);
    let mut imports = None::<TextRange>;
    let mut import_count = 0;
    let mut line_run = None::<TextRange>;
    let multiline = |range: TextRange| text[range].contains('\n');

    while let Some(frame) = frames.last_mut() {
        match frame.children.next() {
            Some(NodeOrToken::Node(node)) => frames.push(FoldFrame::new(node, offset)),
            Some(NodeOrToken::Token(token)) => {
                let kind = vlie_parse_queries::VlieLang::kind_from_raw(token.kind());
                let range = TextRange::at(offset, token.text_len());
                offset = range.end();
                if !kind.is_trivia() {
                    frame.include(range);
                }
                if frame.kind == SyntaxKind::KT_WHEN_EXPR && kind == SyntaxKind::L_BRACE {
                    frame.when_brace.get_or_insert(range.start());
                }
                match kind {
                    SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT => {
                        if multiline(range) {
                            folds.push(FoldingRange {
                                kind: FoldKind::Comment,
                                range,
                            });
                        }
                    }
                    SyntaxKind::LINE_COMMENT => {
                        line_run = Some(line_run.map_or(range, |run| run.cover(range)));
                        continue;
                    }
                    // A blank line or a non-trivia token ends a line-comment run.
                    kind if kind.is_trivia() && token.text().matches('\n').count() <= 1 => continue,
                    _ => {}
                }
                if let Some(run) = line_run.take()
                    && multiline(run)
                {
                    folds.push(FoldingRange {
                        kind: FoldKind::Comment,
                        range: run,
                    });
                }
            }
            None => {
                let Some(frame) = frames.pop() else { break };
                let trimmed = frame
                    .significant
                    .unwrap_or(TextRange::new(frame.start, offset));
                if let Some(range) = frame.block(frames.last().map(|parent| parent.kind), trimmed)
                    && multiline(range)
                {
                    folds.push(FoldingRange {
                        kind: FoldKind::Block,
                        range,
                    });
                }
                if frames.len() == 1
                    && matches!(
                        frame.kind,
                        SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
                    )
                {
                    imports = Some(imports.map_or(trimmed, |range| range.cover(trimmed)));
                    import_count += 1;
                }
                if let Some(parent) = frames.last_mut()
                    && let Some(significant) = frame.significant
                {
                    parent.include(significant);
                }
            }
        }
    }
    if let Some(range) = imports
        && import_count > 1
    {
        folds.push(FoldingRange {
            kind: FoldKind::Imports,
            range,
        });
    }
    if let Some(run) = line_run
        && multiline(run)
    {
        folds.push(FoldingRange {
            kind: FoldKind::Comment,
            range: run,
        });
    }
    // Keep the order of coincident ranges: blocks, imports, then comments.
    folds.sort_by_key(|fold| {
        let kind = match fold.kind {
            FoldKind::Block => 0,
            FoldKind::Imports => 1,
            FoldKind::Comment => 2,
        };
        (fold.range.start(), fold.range.end(), kind)
    });
    folds
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_core::Language;
    use vlie_salsa::TestDb;

    #[test]
    fn folding_covers_bodies_imports_and_comments() {
        for (language, imports, method) in [
            (
                Language::Java,
                "import a.B;\nimport a.C;",
                "void f() {\n    int x;\n  }",
            ),
            (
                Language::Kotlin,
                "import a.B\nimport a.C",
                "fun f() {\n    val x = 1\n  }",
            ),
        ] {
            let body = format!("{{\n  {method}\n}}");
            let text = format!(
                "{imports}\n// one\n// two\n/* multi\nline */\n\
                 class A {body}\n// last\n// tail"
            );
            let mut db = TestDb::new();
            let file = SyntaxDocument::File(db.add_file_lang(&text, language).0);
            let folds = folding_ranges(db.db(), &file);
            let folded: Vec<_> = folds
                .iter()
                .map(|fold| (fold.kind, &text[fold.range]))
                .collect();
            assert_eq!(
                folded,
                [
                    (FoldKind::Imports, imports),
                    (FoldKind::Comment, "// one\n// two"),
                    (FoldKind::Comment, "/* multi\nline */"),
                    (FoldKind::Block, body.as_str()),
                    (FoldKind::Block, &method[method.find('{').unwrap()..]),
                    (FoldKind::Comment, "// last\n// tail"),
                ],
                "{language:?}"
            );
        }
    }

    /// BUG-0925: a `switch` body, a `when` body and a Kotlin lambda fold,
    /// the lambda with its braces (REQ-8802).
    #[test]
    fn switches_whens_and_lambdas_fold() {
        let text = concat!(
            "class A {\n  int f(int x) {\n    switch (x) {\n",
            "      case 1:\n        return 1;\n    }\n    return 0;\n  }\n}\n"
        );
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_java(text).0);
        let folded: Vec<&str> = folding_ranges(db.db(), &file)
            .iter()
            .map(|f| &text[f.range])
            .collect();
        assert_eq!(folded.len(), 3, "{folded:?}");
        assert!(
            folded.iter().any(|f| f.starts_with("{\n      case 1")),
            "{folded:?}"
        );

        let kotlin = concat!(
            "fun f(x: Int) = buildString {\n    when (x) {\n",
            "        1 -> append(\"one\")\n        else -> append(\"other\")\n    }\n}\n"
        );
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_file_at("F.kt", kotlin, Language::Kotlin).0);
        let folded: Vec<&str> = folding_ranges(db.db(), &file)
            .iter()
            .map(|f| &kotlin[f.range])
            .collect();
        assert_eq!(folded.len(), 2, "{folded:?}");
        assert!(
            folded
                .iter()
                .any(|f| f.starts_with("{\n    when") && f.ends_with('}')),
            "{folded:?}"
        );
        assert!(
            folded.iter().any(|f| f.starts_with("{\n        1 ->")),
            "{folded:?}"
        );
    }
}
