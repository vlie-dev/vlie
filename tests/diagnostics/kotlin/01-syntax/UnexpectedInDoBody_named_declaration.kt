//! verdict: kotlinc 2.4.20 reject h=e0625db24e2a1671 SYNTAX@4:5 SYNTAX@6:1 SINGLE_ANONYMOUS_FUNCTION_WITH_NAME_ERROR@9:12
fun doLoop(x: Boolean) {
    do
    fun next() {} //~ K01042 named-declaration
    while (x)
} //~ K01040 missing-body

fun doLoopOnOneLine(x: Boolean) {
    do fun named() {} while (x) //~ K01042 named-declaration
}

fun anonymousBody(x: Boolean) {
    do
    fun() {}
    while (x)
}
