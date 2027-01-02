//! tests: J28014 annotation-without-dimension
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=f7201e17a42d6c35 compiler.err.dc.ref.syntax.error@6:26 compiler.err.dc.ref.syntax.error@10:38
/** Checks. */
interface Checks {
    /** Doc {@link String@Deprecated}. */
    //~^ J28014 annotation-without-dimension
    int AFTER = 1;

    /** Doc {@link String@Deprecated[}. */
    //~^ J28014 annotation-without-dimension
    int OPEN = 1;
}
