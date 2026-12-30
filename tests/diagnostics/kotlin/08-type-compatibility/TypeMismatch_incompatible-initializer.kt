//! verdict: kotlinc 2.4.20 reject h=3bd2fd6a8241ec5b INITIALIZER_TYPE_MISMATCH@4:20
//! tests: K08001 incompatible-initializer
fun f() {
    val b: Boolean = "not a bool"
                  // ^^^^^^^^^^^^ K08001
}
