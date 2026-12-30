//! expect: none
//! varies: the callee follows a receiver
fun f(xs: List<Int>) {
    xs.forEach { return@forEach }
    run outer@{ return@outer }
}
