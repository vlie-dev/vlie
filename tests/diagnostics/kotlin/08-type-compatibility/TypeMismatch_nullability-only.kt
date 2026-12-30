//! verdict: kotlinc 2.4.20 reject h=9762e30abdb4af03 INITIALIZER_TYPE_MISMATCH@5:22 NULL_FOR_NONNULL_TYPE@6:25
//! tests: K08001 nullability-only
fun nullable(): String? = null
fun use() {
    val text: String = nullable() //~ K12001
    val other: String = null //~ K12002
}
