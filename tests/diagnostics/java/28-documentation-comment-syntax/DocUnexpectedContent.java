//! tests: J28016 doc-root-with-content
//! tests: J28016 see-of-no-reference
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=16e8cffcc77ff7ea compiler.err.dc.unexpected.content@7:23 compiler.err.dc.unexpected.content@12:15
/** Checks. */
interface Checks {
    /** Doc {@docRoot a} here. */
    //~^ J28016 doc-root-with-content
    int A = 1;

    /** Doc.
     * @see 123 */
    //~^ J28016 see-of-no-reference
    int B = 2;
}
