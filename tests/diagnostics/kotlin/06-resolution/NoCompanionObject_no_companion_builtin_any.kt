//! verdict: kotlinc 2.4.20 reject h=896b033688a4b8d2 NO_COMPANION_OBJECT@4:13 NO_COMPANION_OBJECT@6:13
//! tests: K06009 no-companion-builtin-any
fun f() {
    val x = Any
         // ^^^ K06009
    val y = Comparable
         // ^^^^^^^^^^ K06009
}
