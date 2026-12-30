//! tests: K01040 named-declaration-recovery
//! tests: K01040 anonymous-body
//! verdict: kotlinc 2.4.20 reject h=a0bf234bcb25f771 SYNTAX@8:5 UNRESOLVED_REFERENCE@14:5 SYNTAX@14:9 SINGLE_ANONYMOUS_FUNCTION_WITH_NAME_ERROR@16:29 SINGLE_ANONYMOUS_FUNCTION_WITH_NAME_ERROR@21:19 SINGLE_ANONYMOUS_FUNCTION_WITH_NAME_ERROR@22:39
// A declaration with a name is no loop body. On a line of its own it is the
// next statement, and a function or an object with no name is a body.
fun whileLoop(x: Boolean) {
    while (x)
    fun next() {} //~ K01040 named-declaration
    next()
}

fun whileLoopBeforeObjectAndClass(x: Boolean) {
    while (x)
    data class Next(val a: Int) //~ K01040 named-declaration
    while (x)
    @Suppress("unused") fun annotated() {} //~ K01040 named-declaration
    println(Next(1))
}

fun whileLoopOnOneLine(x: Boolean) {
    while (x) fun named() {} //~ K01040 named-declaration
    while (x) @Suppress("unused") fun annotated() {} //~ K01040 named-declaration
}

fun anonymousBodies(x: Boolean) {
    while (x)
    fun() {}
    while (x)
    fun String.() {}
    while (x)
    object {}
}
