//! tests: J28023 markdown-label-defined-only-as-code
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=a389925499b4562e compiler.err.dc.ref.not.found@11:6 compiler.err.dc.ref.not.found@11:19 compiler.err.dc.ref.not.found@15:6

/// ```
/// [Fenced]: http://x
/// ```
///
///     [Indented]: http://x
///
/// [Fenced] and [Indented] and [Real] and [Quoted]
///
/// [Real]: http://x
/// text
/// [Late]: http://x
///
/// > [Quoted]: http://x
class UnresolvedDocReferenceMarkdownDefinitions {}
//~^^^^^^^^ J28023 markdown-label-defined-only-as-code
//~^^^^^^^^^ J28023 markdown-label-defined-only-as-code
//~^^^^^^ J28023 markdown-label-defined-only-as-code
