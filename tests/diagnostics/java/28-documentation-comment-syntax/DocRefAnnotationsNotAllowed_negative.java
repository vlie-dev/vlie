//! tests: J28012 type-without-annotation
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=147167bdeacaedee
/** Checks. */
interface Negative {
    /** Doc {@link Deprecated} and {@link java.util.List<String>}. */
    int PLAIN = 1;

    /** Doc {@link String @Deprecated String} and {@code @Deprecated String}. */
    int LABEL = 1;

    /** Doc.
     * @see String#equals(Object) @Deprecated */
    int SEE = 1;
}
