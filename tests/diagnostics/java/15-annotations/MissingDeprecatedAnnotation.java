//! tests: J15016 deprecated-tag-without-annotation
//! verdict: javac 27.0.1.1 accept h=33bdd861d373bb3e compiler.warn.missing.deprecated.annotation@4:1 compiler.warn.missing.deprecated.annotation@11:10 compiler.warn.missing.deprecated.annotation@15:5 compiler.warn.missing.deprecated.annotation@19:9 compiler.warn.missing.deprecated.annotation@19:12 compiler.warn.missing.deprecated.annotation@25:9 compiler.warn.missing.deprecated.annotation@30:5 compiler.warn.missing.deprecated.annotation@34:5
/** @deprecated use Next */
class Old {
//~^ J15016 deprecated-tag-without-annotation
    /**
     * Returns nothing.
     *
     * @deprecated use run
     */
    void go() {}
    //~^ J15016 deprecated-tag-without-annotation

    /** @deprecated */
    Old() {}
    //~^ J15016 deprecated-tag-without-annotation

    /** @deprecated */
    int a, b;
    //~^ J15016 deprecated-tag-without-annotation
    //~^^ J15016 deprecated-tag-without-annotation

    enum Kind {
        /** @deprecated */
        LEGACY
        //~^ J15016 deprecated-tag-without-annotation
    }

    /** @deprecated */
    interface Port {}
    //~^ J15016 deprecated-tag-without-annotation

    /** @deprecated */
    record Pair(int left) {}
    //~^ J15016 deprecated-tag-without-annotation
}
