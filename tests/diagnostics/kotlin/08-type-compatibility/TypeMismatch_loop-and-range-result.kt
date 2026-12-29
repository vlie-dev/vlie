//! tests: K08001 loop-and-range-result
//! verdict: kotlinc 2.4.20 reject h=9a53f94b8e37df6d INITIALIZER_TYPE_MISMATCH@6:13 INITIALIZER_TYPE_MISMATCH@8:20 INITIALIZER_TYPE_MISMATCH@9:22
// A loop variable's written type is checked, `..<` gives a range, and unary
// `+` keeps its operand's type.
fun test(xs: List<Int>, u: Int) {
    for (n: String in xs) println(n) //~ K08001
    for (n: Int in xs) println(n)
    val range: Int = 0..<3 //~ K08001
    val text: String = +u //~ K08001
    val good: Int = +u
}
