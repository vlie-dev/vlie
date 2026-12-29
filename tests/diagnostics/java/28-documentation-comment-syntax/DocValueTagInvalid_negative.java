//! tests: J28026 constant-value
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 accept h=8ffcb67a1d467f75

/** Holds {@value Integer#MAX_VALUE} and {@value #K}. */
class Negative {
    /** K is {@value}, or {@value %04d}. */
    static final int K = 1;

    /** S is {@value #S}. */
    final String S = "a" + K;
}
