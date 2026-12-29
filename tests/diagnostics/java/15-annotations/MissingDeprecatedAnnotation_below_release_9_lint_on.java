//! release: 8
//! xlint: dep-ann
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=a5b720f84c938d78 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.missing.deprecated.annotation@6:1 compiler.warn.missing.deprecated.annotation@9:10 compiler.warn.missing.deprecated.annotation@13:9
/** @deprecated use Next */
class Old {
//~^ J15016 below-release-9-lint-on
    /** @deprecated use run */
    void go() {}
    //~^ J15016 below-release-9-lint-on

    /** @deprecated */
    int a;
    //~^ J15016 below-release-9-lint-on
}
