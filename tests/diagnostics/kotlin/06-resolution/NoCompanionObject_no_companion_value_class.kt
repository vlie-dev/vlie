//! verdict: kotlinc 2.4.20 reject h=3b97cf3d7ecf2bf3 NO_COMPANION_OBJECT@7:13
//! tests: K06009 no-companion-value-class
@JvmInline
value class Meters(val amount: Int)

fun f() {
    val x = Meters
         // ^^^^^^ K06009
}
