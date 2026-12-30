//! varies: the syntax error is in a `catch` header
//! tests: K21001 syntax-error-in-other-body
//! at: K01044@11:16 K01001@11:17 K01006@11:23 K01020@13:1
//! verdict: kotlinc 2.4.20 reject h=26803fe2e973e213 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@11:9 SYNTAX@11:16 SYNTAX@11:17 SYNTAX@11:23 SYNTAX@11:23 SYNTAX@13:1 UNINITIALIZED_VARIABLE@17:13
// What recovery reads as the parameter of the clause reads no local.
fun open(name: String) {
    val opened: String
    try {
        opened = name
    } catch (
        println(opened)
    }
}

fun close() {
    val closed: String
    println(closed) //~ K21001 syntax-error-in-other-body
}
