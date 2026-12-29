//! tests: J28010 spec-without-title
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=8b0044bd52570879 compiler.err.dc.no.title@7:37
/** Checks. */
interface Checks {
    /** Doc.
     * @spec https://example.com/spec */
    //~^ J28010 spec-without-title
    int A = 1;
}
