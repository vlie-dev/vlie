//! expect: none
//! tests: K01001 closed-groups
//! verdict: kotlinc 2.4.20 accept h=e051b8d9c03790fb
fun g(a: Int) {}
val h: (Int) -> Unit = {}
fun f(c: Boolean, a: List<Int>) {
    while (c) { g((1 + 2)) }
    for (x in a) { g(x) }
    if (c) { g(1) }
}
