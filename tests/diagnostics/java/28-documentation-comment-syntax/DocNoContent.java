//! tests: J28008 see-without-reference
//! tests: J28008 inline-tag-without-content
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=d3f1f1d002f4fd7c compiler.err.dc.no.content@8:11 compiler.err.dc.no.content@12:19 compiler.err.dc.no.content@16:28
/** Checks. */
interface Checks {
    /** Doc.
     * @see */
    //~^ J28008 see-without-reference
    int A = 1;

    /** Doc {@index} here. */
    //~^ J28008 inline-tag-without-content
    int B = 2;

    /** Doc {@systemProperty} here. */
    //~^ J28008 inline-tag-without-content
    int C = 3;
}
