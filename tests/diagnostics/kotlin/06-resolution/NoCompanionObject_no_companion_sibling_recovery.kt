//! verdict: kotlinc 2.4.20 reject h=4520ce6c061763d6 NO_COMPANION_OBJECT@8:13 UNRESOLVED_REFERENCE@10:7 NO_COMPANION_OBJECT@11:10
//! tests: K06009 no-companion-sibling-recovery
class Widget

fun take(a: Any, b: Int) {}

fun f() {
    val w = Widget
         // ^^^^^^ K06009
    w.missing
    take(Widget, 1)
      // ^^^^^^ K06009
    val ok = 1 + 2
    take(ok, ok)
}
