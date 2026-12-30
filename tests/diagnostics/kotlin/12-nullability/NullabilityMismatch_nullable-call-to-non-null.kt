//! verdict: kotlinc 2.4.20 reject h=8bf9009b2df7d6a4 INITIALIZER_TYPE_MISMATCH@6:19
//! tests: K12001 nullable-call-to-non-null
fun find(): String? = null

fun f() {
    val x: String = find()
                 // ^^^^^^ K12001
}
