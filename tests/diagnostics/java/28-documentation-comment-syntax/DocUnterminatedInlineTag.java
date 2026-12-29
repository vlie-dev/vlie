//! tests: J28017 inline-tag-never-closed
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=b20a0a64929edf41 compiler.err.dc.unterminated.inline.tag@6:24
/** Checks. */
interface Checks {
    /** Doc {@code value */
    //~^ J28017 inline-tag-never-closed
    int A = 1;
}
