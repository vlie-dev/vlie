//! tests: J28007 entity-without-semicolon
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=d8c913b134fca5e3 compiler.err.dc.missing.semicolon@6:17 compiler.err.dc.missing.semicolon@10:16
/** Checks. */
interface Checks {
    /** Doc a &lt b. */
    //~^ J28007 entity-without-semicolon
    int A = 1;

    /** Doc &#64 sign. */
    //~^ J28007 entity-without-semicolon
    int B = 2;
}
