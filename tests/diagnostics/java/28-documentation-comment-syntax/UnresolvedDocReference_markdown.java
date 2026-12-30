//! tests: J28023 markdown-reference-link
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=a6bbd3fff4b2efa0 compiler.err.dc.ref.not.found@5:12 compiler.err.dc.ref.not.found@5:32 compiler.err.dc.ref.not.found@7:10

/// Holds [Missing] and [text][Gone].
///
/// @see Nope
class UnresolvedDocReferenceMarkdown {}
//~^^^^ J28023 markdown-reference-link
//~^^^^^ J28023 markdown-reference-link
//~^^^^ J28023 markdown-reference-link
