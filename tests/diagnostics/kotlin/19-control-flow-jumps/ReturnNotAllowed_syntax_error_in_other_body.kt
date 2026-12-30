//! tests: K19009 syntax-error-in-other-body
//! at: K01048@11:33 K01070@12:23
//! verdict: kotlinc 2.4.20 reject h=cdd2930c3bc44661 RETURN_NOT_ALLOWED@11:25 SYNTAX@11:33 TOO_MANY_ARGUMENTS@11:34 RETURN_NOT_ALLOWED@12:14 SYNTAX@12:22 RETURN_NOT_ALLOWED@16:14
// Whether a lambda's `return` may leave the function depends on the function
// the call resolves to, which a syntax error in the same body can change. A
// `return` in another body is still reported.
fun stored(block: () -> Unit) = block()

fun broken() {
    listOf(1).forEach({ return }, )
    listOf(1).forEach({ return } 2)
    stored { return ( }
}

fun other() {
    stored { return }
//           ^ K19009 syntax-error-in-other-body
}
