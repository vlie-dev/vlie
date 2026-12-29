//! verdict: kotlinc 2.4.20 reject h=a0aee50e24e6792a NULL_FOR_NONNULL_TYPE@4:18
//! tests: K12002 null-literal-for-non-null-primitive
fun f() {
    val n: Int = null
              // ^^^^ K12002
}
