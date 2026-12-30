//! verdict: kotlinc 2.4.20 reject h=bc22220e60b331be IMPLICIT_NOTHING_RETURN_TYPE@3:5 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K10002 recovery
fun rethrow(e: RuntimeException) = throw e
                              // ^^^^^^^^^ K10002

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
