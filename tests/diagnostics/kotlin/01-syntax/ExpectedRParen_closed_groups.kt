//! expect: none
//! tests: K01001 closed-groups
fun g(a: Int) {}
val h: (Int) -> Unit = {}
fun f(c: Boolean, a: List<Int>) {
    while (c) { g((1 + 2)) }
    for (x in a) { g(x) }
    if (c) { g(1) }
}
