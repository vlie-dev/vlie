//! verdict: kotlinc 2.4.20 reject h=3ce85062835377aa SYNTAX@3:10 UNRESOLVED_REFERENCE@4:14 SYNTAX@4:15
fun calls(x: Int) {
    use(1 2) //~ K01048 two-arguments-without-comma
    use(x, x x) //~ K01048 two-arguments-without-comma
}

fun use(vararg x: Int) {}
