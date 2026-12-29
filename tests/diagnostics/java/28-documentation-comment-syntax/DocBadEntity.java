//! tests: J28001 ampersand-starts-no-entity
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=4bdb1afc5510bfdb compiler.err.dc.bad.entity@6:14 compiler.err.dc.bad.entity@10:15 compiler.err.dc.bad.entity@10:24
/** Checks. */
interface Checks {
    /** Fish & chips. */
    //~^ J28001 ampersand-starts-no-entity
    int A = 1;

    /** Code &#; and &#x; here. */
    //~^ J28001 ampersand-starts-no-entity
    //~^^ J28001 ampersand-starts-no-entity
    int B = 2;
}
