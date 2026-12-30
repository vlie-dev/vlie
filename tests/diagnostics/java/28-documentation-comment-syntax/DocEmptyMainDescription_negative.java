//! tests: J28021 deprecated-tag-or-description
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=808e455d128488a5
/** Checks. */
interface Checks {
    /** @deprecated use B */
    @Deprecated
    int A = 1;

    /** Doc.
     * @since 1 */
    int B = 2;
}
