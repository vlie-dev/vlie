//! verdict: kotlinc 2.4.20 reject h=b22199f63c62ddd1 SYNTAX@4:9 SYNTAX@4:11 SYNTAX@8:11 SYNTAX@12:13 SYNTAX@16:9 SYNTAX@16:12
fun conditions(x: Any) {
    when (x) {
        is -> {} //~ K01046 missing-operand
        else -> {}
    }
    when (x) {
        in -> {} //~ K01046 missing-operand
        else -> {}
    }
    when (x) {
        1 if -> {} //~ K01046 missing-operand
        else -> {}
    }
    when (x) {
        !is -> {} //~ K01046 missing-operand
        else -> {}
    }
}
