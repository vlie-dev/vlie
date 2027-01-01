//! enable: K20003
//! options: -Xreport-all-warnings
//! at: K01022@11:1 K01022@15:16
//! verdict: kotlinc 2.5.0 reject h=d2427892468fa924 SYNTAX@10:23 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@11:1 SYNTAX@15:16 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@20:1
// A body with a syntax error reports no missing return and no unreachable
// code, because recovery can drop the statement that decides either. Other
// bodies keep both.
fun broken(flag: Boolean): Int {
    if (flag) return 1
    val pending: Int =
}

fun brokenAfterReturn(): Int {
    return 1
    println(2 +)
}

fun missingReturn(flag: Boolean): Int {
    if (flag) return 1
} //~ K20001 syntax-error-in-other-body

fun unreachable(): Int {
    return 1
    println(2)
//  ^ K20003 syntax-error-in-other-body
}

fun complete(flag: Boolean): Int {
    if (flag) return 1
    return 2
}
