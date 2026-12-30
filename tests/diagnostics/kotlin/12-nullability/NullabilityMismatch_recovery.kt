//! verdict: kotlinc 2.5.0 reject h=9e225952b74ca52a INITIALIZER_TYPE_MISMATCH@6:21 INITIALIZER_TYPE_MISMATCH@11:20
//! tests: K12001 recovery
fun find(): String? = null

fun f() {
    val x: String = find()
                 // ^^^^^^ K12001
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
