//! verdict: kotlinc 2.4.20 reject h=8b48189db15cb985 CANNOT_INFER_PARAMETER_TYPE@6:13 INITIALIZER_TYPE_MISMATCH@11:20
//! tests: K10003 recovery
fun <T> pick(): T = TODO()

fun useIt() {
    val x = pick()
         // ^^^^^^ K10003
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
