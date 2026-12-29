//! tests: J28012 annotated-parameter-type
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=bca841fe2faa0ac8 compiler.err.dc.ref.annotations.not.allowed@6:34
/** Checks. */
interface Checks {
    /** Doc {@link Object#equals(@Deprecated Object)}. */
    //~^ J28012 annotated-parameter-type
    int A = 1;
}
