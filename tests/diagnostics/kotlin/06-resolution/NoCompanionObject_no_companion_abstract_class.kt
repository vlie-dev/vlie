//! verdict: kotlinc 2.4.20 reject h=26957782c8ff92d3 NO_COMPANION_OBJECT@6:13
//! tests: K06009 no-companion-abstract-class
abstract class Base

fun f() {
    val x = Base
         // ^^^^ K06009
}
