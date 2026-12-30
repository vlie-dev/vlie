//! tests: J28011 spec-with-url-and-title
//! tests: J28008 see-with-reference-string-or-link
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=ca47ef35b225be30
/** Checks. */
interface Checks {
    /** Doc.
     * @spec https://example.com/spec The Example Specification
     * @see Object
     * @see "The book"
     * @see <a href="https://example.com">Example</a>
     */
    int A = 1;
}
