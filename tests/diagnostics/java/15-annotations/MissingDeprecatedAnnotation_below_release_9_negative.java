//! tests: J15016 below-release-9-without-the-lint
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=6641226a27574938 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
/** @deprecated use Next */
class Old {
    /** @deprecated use run */
    void go() {}

    /** @deprecated */
    int a;
}
