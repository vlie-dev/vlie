//! tests: J28018 parameter-list-never-closed
//! tests: J28018 type-arguments-never-closed
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=29dcea5ca57cb990 compiler.err.dc.unterminated.signature@8:26 compiler.err.dc.unterminated.signature@13:32
/** Checks. */
interface Checks {
    /** Doc.
     * @see String#equals( */
    //~^ J28018 parameter-list-never-closed
    int A = 1;

    /** Doc.
     * @see java.util.Set<String */
    //~^ J28018 type-arguments-never-closed
    int B = 2;
}
