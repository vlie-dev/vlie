//! tests: J30002 inside-deprecated-local-or-parameter
//! tests: J15017 deprecated-on-local-or-parameter
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=e4bad3cdc56b7372 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@19:25 compiler.warn.has.been.deprecated@19:30 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@24:32 compiler.warn.has.been.deprecated@26:18
// A deprecated local variable or parameter suppresses nothing: javac's
// `Lint.augment` drops the `deprecation` lint only inside a declaration a
// use can see deprecated, so a use of a deprecated method in the
// initializer of a `@Deprecated` local, or in a method whose parameter is
// `@Deprecated`, is still a warning (REQ-5798).
class U {
    @Deprecated
    static int old() {
        return 0;
    }
}

class V {
    void local() {
        @Deprecated int x = U.old();
//~^ J15017 deprecated-on-local-or-parameter
//~^^ J30002 inside-deprecated-local-or-parameter
    }

    void param(@Deprecated int p) {
//~^ J15017 deprecated-on-local-or-parameter
        int y = U.old();
//~^ J30002 inside-deprecated-local-or-parameter
    }
}
