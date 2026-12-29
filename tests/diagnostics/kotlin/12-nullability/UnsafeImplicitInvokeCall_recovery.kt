//! verdict: kotlinc 2.4.20 reject h=52dbfafb02a38d5f UNSAFE_IMPLICIT_INVOKE_CALL@3:33 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K12006 recovery
fun run(g: (() -> Int)?): Int = g()
                             // ^^^ K12006

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
