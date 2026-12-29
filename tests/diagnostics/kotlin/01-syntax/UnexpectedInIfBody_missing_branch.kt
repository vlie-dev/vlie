//! verdict: kotlinc 2.4.20 reject h=8dffc72609f6eb10 SYNTAX@4:1 INVALID_IF_AS_EXPRESSION@7:13 SYNTAX@8:5
fun branches(x: Boolean) {
    if (x) {} else
} //~ K01039 missing-branch

fun value(x: Boolean): Int {
    val y = if (x) 1 else
    val z = 2 //~ K01039 missing-branch
    return z
}
