//! tests: J28011 spec-without-url
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=5be837bf0439bdb4 compiler.err.dc.no.url@7:12
/** Checks. */
interface Checks {
    /** Doc.
     * @spec */
    //~^ J28011 spec-without-url
    int A = 1;
}
