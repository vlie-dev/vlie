//! release: 25
//! tests: J15017 inside-deprecated-declaration
//! expect: none
//! xlint: deprecation
//! verdict: javac 25.0.5 accept h=db8d7bcbb7e795f3
// A deprecated declaration drops the `deprecation` lint inside it, as javac's
// `Lint.augment` does, so `@Deprecated` on a parameter or a local of a
// method that `@Deprecated`, a doc comment's `@deprecated` tag or a
// deprecated enclosing class deprecates is no warning (REQ-5798).
class Holder {
    @Deprecated
    static <T, U> T annotated(U param, @Deprecated int p) {
        @Deprecated int x = 1;
        return null;
    }

    /** @deprecated replaced */
    @SuppressWarnings("dep-ann")
    void documented(@Deprecated int p) {}

    @Deprecated
    static class Old {
        void m(@Deprecated int p) {}
    }
}
