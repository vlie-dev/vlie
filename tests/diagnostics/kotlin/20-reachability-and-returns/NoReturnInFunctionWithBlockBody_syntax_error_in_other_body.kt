//! options: -Xreport-all-warnings
//! at: K01022@10:1 K01022@14:16
//! verdict: kotlinc 2.4.20 reject h=d2427892468fa924 UNUSED_VARIABLE@9:9 SYNTAX@9:23 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@10:1 UNREACHABLE_CODE@14:5 SYNTAX@14:16 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@19:1 UNREACHABLE_CODE@23:5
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
