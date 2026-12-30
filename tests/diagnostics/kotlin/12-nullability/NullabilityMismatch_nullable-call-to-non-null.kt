//! verdict: kotlinc 2.5.0 reject h=8bf9009b2df7d6a4 INITIALIZER_TYPE_MISMATCH@6:21
//! tests: K12001 nullable-call-to-non-null
fun find(): String? = null

fun f() {
    val x: String = find()
                 // ^^^^^^ K12001
}
