//! tests: J28020 class-without-constructor
//! xlint: -Xdoclint
//! verdict: javac 25.0.5 accept h=8fc9ab5f289fdf1e compiler.warn.dc.default.constructor@5:1 compiler.warn.dc.default.constructor@8:12
/** Checks. */
class Checks {
//~^ J28020 class-without-constructor
    /** Doc. */
    static class Nested { }
    //~^ J28020 class-without-constructor
}
