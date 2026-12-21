annotation class Deprecated2

fun take(r: () -> Any) {}

fun f() {
    take(::Deprecated2)
      // ^^^^^^^^^^^^^ K06012
}
