//! tests: J28025 type-variable-chain-declared
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=7660d0e7e4283a24

/** Holds. */
class Negative {
    /** F.
     * @throws T declared
     * @throws X unchecked through its bound */
    <T extends U, U extends Exception, X extends Y, Y extends RuntimeException> void f()
            throws T {}
}
