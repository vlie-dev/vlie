//! verdict: kotlinc 2.4.20 reject h=8a32d06a52cc9999 SYNTAX@4:5 SYNTAX@7:5 SINGLE_ANONYMOUS_FUNCTION_WITH_NAME_ERROR@9:16
fun branches(x: Boolean) {
    if (x)
    fun first() {} //~ K01039 named-declaration
    first()
    if (x) println() else
    fun second() {} //~ K01039 named-declaration
    second()
    if (x) fun named() {} //~ K01039 named-declaration
}

fun anonymousBranches(x: Boolean) {
    if (x)
    fun() {}
    else
    object {}
}
