//! verdict: kotlinc 2.4.20 reject h=02d23f03e05d4cde RECURSION_IN_INLINE@4:5 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K11001 recovery
inline fun f() {
    f()
 // ^^^ K11001
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
