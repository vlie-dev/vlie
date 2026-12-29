//! verdict: kotlinc 2.4.20 reject h=99640a3845517437 NULL_FOR_NONNULL_TYPE@4:21 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K12002 recovery
fun f() {
    val s: String = null
                 // ^^^^ K12002
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
