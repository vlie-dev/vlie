//! verdict: kotlinc 2.4.20 reject h=702a8f50d14e5f0c SYNTAX@3:13 TOO_MANY_ARGUMENTS@3:14 SYNTAX@3:15 SYNTAX@3:15
fun index(xs: List<Int>) {
    use(xs[0 1]) //~ K01002 two-arguments-without-comma
}

fun use(x: Any) {}
