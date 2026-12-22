class Widget

fun take(a: Any) {}

fun f() {
    take(Widget)
      // ^^^^^^ K06009
}
