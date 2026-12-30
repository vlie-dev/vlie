//! tests: J28006 unclosed-tag
//! tests: J28006 less-than-starts-no-tag
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=fb577fcaf569245c compiler.err.dc.malformed.html@7:13 compiler.err.dc.malformed.html@11:15
/** Checks. */
interface Checks {
    /** Doc <b bold */
    //~^ J28006 unclosed-tag
    int A = 1;

    /** Doc a < b here. */
    //~^ J28006 less-than-starts-no-tag
    int B = 2;
}
