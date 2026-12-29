//! tests: J28013 text-after-parameter-list
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=f0c0d1e2e14c6237 compiler.err.dc.ref.bad.parens@7:22 compiler.err.dc.ref.bad.parens@12:21
/** Checks. */
interface Checks {
    /** Doc.
     * @see #run((int)) */
    //~^ J28013 text-after-parameter-list
    int A = 1;

    /** Doc.
     * @see #run(int)x */
    //~^ J28013 text-after-parameter-list
    int B = 2;

    /** Doc.
     * @param x the x */
    void run(int x);
}
