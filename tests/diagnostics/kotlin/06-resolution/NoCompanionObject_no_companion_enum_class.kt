//! verdict: kotlinc 2.4.20 reject h=ba4c6a599dc031b1 NO_COMPANION_OBJECT@6:13
//! tests: K06009 no-companion-enum-class
enum class Color { RED, GREEN }

fun f() {
    val x = Color
         // ^^^^^ K06009
}
