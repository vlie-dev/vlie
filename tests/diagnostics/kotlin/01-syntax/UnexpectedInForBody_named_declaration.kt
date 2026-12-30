//! tests: K01041 named-declaration-recovery
//! tests: K01041 anonymous-body
//! verdict: kotlinc 2.4.20 reject h=0e608f2839c05f37 SYNTAX@6:5 SYNTAX@12:5 SINGLE_ANONYMOUS_FUNCTION_WITH_NAME_ERROR@13:23
fun forLoop(xs: List<Int>) {
    for (x in xs)
    fun next() {} //~ K01041 named-declaration
    next()
}

fun forLoopBeforeExtension(xs: List<Int>) {
    for (x in xs)
    fun String.next() {} //~ K01041 named-declaration
    for (x in xs) fun named() {} //~ K01041 named-declaration
    "".next()
}

fun anonymousBodies(xs: List<Int>) {
    for (x in xs)
    fun(y: Int) = y
}
