//! verdict: kotlinc 2.4.20 reject h=913c6a04581b75f6 INITIALIZER_TYPE_MISMATCH@4:16
//! tests: K08001 incompatible-initializer
fun f() {
    val n: Int = "text"
              // ^^^^^^ K08001
}
