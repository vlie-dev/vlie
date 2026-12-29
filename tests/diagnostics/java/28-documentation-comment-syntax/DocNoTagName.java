//! tests: J28009 at-sign-without-name
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=04f929e7d9a4d17e compiler.err.dc.no.tag.name@7:9 compiler.err.dc.no.tag.name@11:15
/** Checks. */
interface Checks {
    /** Doc.
     * @ */
    //~^ J28009 at-sign-without-name
    int A = 1;

    /** Doc {@ x} here. */
    //~^ J28009 at-sign-without-name
    int B = 2;
}
