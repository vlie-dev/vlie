//! tests: K01042 named-declaration-recovery
//! tests: K01042 anonymous-body
//! verdict: kotlinc 2.4.20 reject h=e0625db24e2a1671 SYNTAX@6:5 SYNTAX@8:1 SINGLE_ANONYMOUS_FUNCTION_WITH_NAME_ERROR@11:12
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
