//! tests: J28028 return-on-value-method
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=5916a852707c48ea

/** Holds. */
@interface Negative {
    /** V.
     * @return the v */
    int v();
}
