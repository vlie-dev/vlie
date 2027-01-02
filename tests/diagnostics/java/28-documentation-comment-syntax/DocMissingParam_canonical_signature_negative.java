//! tests: J28022 documented-or-inherited-parameters
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=e6f7c702c3924a74
/** Record.
 * @param text value
 */
record R(String text) {
    /** Constructor. */
    R(java.lang.String text) { this.text = text; }
}

/** Record.
 * @param names values
 */
record Q(String[] names) {
    /** Constructor. */
    Q(java.lang.String names[]) { this.names = names; }
}
