//! tests: J15016 annotated-or-no-block-tag
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7bd0ad093701c4cf
class Old {
    /** @deprecated */
    @Deprecated
    void annotated() {}

    /** @deprecated */
    @java.lang.Deprecated
    void qualified() {}

    /** Mentions @deprecated mid-line. */
    void mention() {}

    /** {@deprecated} */
    void inline() {}

    /** @deprecatedSoon */
    void longerWord() {}

    /* @deprecated */
    void plainComment() {}

    void local() {
        /** @deprecated */
        int x = 0;
    }
}
