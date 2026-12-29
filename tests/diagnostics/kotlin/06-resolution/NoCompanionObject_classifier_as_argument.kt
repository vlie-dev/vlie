//! verdict: kotlinc 2.4.20 reject h=e0e8b2b801d9ca65 NO_COMPANION_OBJECT@8:10
//! tests: K06009 classifier-as-argument
class Widget

fun take(a: Any) {}

fun f() {
    take(Widget)
      // ^^^^^^ K06009
}
