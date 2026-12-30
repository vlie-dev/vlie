//! tests: J28001 named-and-numeric-entities
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=fd12ab1ed6e9447c
/** Checks. */
interface Checks {
    /** Fish &amp; chips, &#64; and &#x41;. */
    int A = 1;

    /** An ampersand in {@code a & b} and {@literal c & d}. */
    int B = 2;
}
