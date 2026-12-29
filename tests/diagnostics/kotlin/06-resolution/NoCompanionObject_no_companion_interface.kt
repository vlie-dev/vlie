//! verdict: kotlinc 2.4.20 reject h=39e849d551ccbe4c NO_COMPANION_OBJECT@6:13
//! tests: K06009 no-companion-interface
interface Shape

fun f() {
    val x = Shape
         // ^^^^^ K06009
}
