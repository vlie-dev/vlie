//! verdict: kotlinc 2.4.20 reject h=ebd9278cd7b2f84e SYNTAX@3:13 SYNTAX@3:13 SYNTAX@4:15 SYNTAX@4:15 SYNTAX@5:13
fun checks(x: Any, xs: List<Any>) {
    use(x is) //~ K01052 missing-operand
    use(x !is ) //~ K01052 missing-operand
    use(x in ) //~ K01052 missing-operand
}

fun use(x: Any?) {}
