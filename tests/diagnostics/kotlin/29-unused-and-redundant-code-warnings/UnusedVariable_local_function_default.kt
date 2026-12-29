//! tests: K29001 local-function-default
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1d4ffd144ce71475 REDUNDANT_SINGLE_EXPRESSION_STRING_TEMPLATE@13:25
fun localDefault(): Int {
    val base = 3
    fun g(a: Int = base) = a
    return g()
}

fun templateDefault(): String {
    val name = "a"
    fun g(s: String = "$name") = s
    return g()
}
