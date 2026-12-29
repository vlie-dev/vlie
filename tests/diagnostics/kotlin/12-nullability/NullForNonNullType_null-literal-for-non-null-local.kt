//! verdict: kotlinc 2.4.20 reject h=7c11d6d6e4fa6b58 NULL_FOR_NONNULL_TYPE@4:21
//! tests: K12002 null-literal-for-non-null-local
fun f() {
    val s: String = null
                 // ^^^^ K12002
}
