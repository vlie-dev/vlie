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
