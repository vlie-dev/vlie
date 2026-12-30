//! tests: J28005 unclosed-cdata
//! tests: J28005 bang-starts-nothing
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=d6912128e13fbf52 compiler.err.dc.invalid.html@7:23 compiler.err.dc.invalid.html@11:14
/** Checks. */
interface Checks {
    /** Doc <![CDATA[ x */
    //~^ J28005 unclosed-cdata
    int A = 1;

    /** Doc <!foo> here. */
    //~^ J28005 bang-starts-nothing
    int B = 2;
}
