//! tests: J15016 tag-in-an-earlier-doc-comment
//! verdict: javac 27.0.1.1 accept h=9651d933780b750f compiler.warn.missing.deprecated.annotation@6:10
class Old {
    /** @deprecated */
    /** Runs. */
    void go() {}
    //~^ J15016 tag-in-an-earlier-doc-comment
}
