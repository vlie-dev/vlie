//! tests: J28006 well-formed-html
//! tests: J28005 comment-doctype-and-cdata
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=5651cdc2bc90ffb2
/** Checks. */
interface Checks {
    /** Doc <b>bold</b> and <i>italic</i> <!-- note --> <![CDATA[ x ]]>. */
    int A = 1;

    /** Doc {@code a < b} and a &lt; b. */
    int B = 2;
}
