//! tests: J28017 markdown-last-run-attaches
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=119ece1992d8c0e8 compiler.err.dc.unterminated.inline.tag@8:56 compiler.err.dc.unterminated.inline.tag@13:29
/// Checks.
interface Checks {
    /// A run javac drops, {@code never closed

    /// The run that documents, {@code also never closed
    //~^ J28017 markdown-last-run-attaches
    int A = 1;

    /// An unclosed span `{@code x} is text from its second character.
    /// So {@code y is a tag.
    //~^ J28017 markdown-last-run-attaches
    int B = 2;
}
