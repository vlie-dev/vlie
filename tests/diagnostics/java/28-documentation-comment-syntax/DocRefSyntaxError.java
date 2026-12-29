//! tests: J28014 malformed-parameter-type
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=6be680d865b7fa8c compiler.err.dc.ref.syntax.error@7:23
/** Checks. */
interface Checks {
    /** Doc.
     * @see #run(int [) */
    //~^ J28014 malformed-parameter-type
    int A = 1;

    /** Doc.
     * @param x the x */
    void run(int x);
}
