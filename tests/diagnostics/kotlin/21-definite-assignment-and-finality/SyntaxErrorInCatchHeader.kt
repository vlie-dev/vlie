//! at: K01044@9:16 K01044@9:17 K01044@9:23 K01020@11:1
//! verdict: kotlinc 2.4.20 reject h=26803fe2e973e213 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@9:9 SYNTAX@9:16 SYNTAX@9:17 SYNTAX@9:23 SYNTAX@9:23 SYNTAX@11:1 UNINITIALIZED_VARIABLE@15:13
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
