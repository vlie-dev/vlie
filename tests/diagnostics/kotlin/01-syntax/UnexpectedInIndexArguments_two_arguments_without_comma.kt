//! verdict: kotlinc 2.4.20 reject h=cb26f57fbb70f2e6 SYNTAX@3:13 TOO_MANY_ARGUMENTS@3:14 SYNTAX@3:15 SYNTAX@3:15
fun index(xs: List<Int>) {
    use(xs[0 1]) //~ K01049 two-arguments-without-comma
}

fun use(x: Any) {}
