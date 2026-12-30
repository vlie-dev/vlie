//! tests: K08001 incompatible-initializer
//! varies: a preceding body grows while the initializer stays unchanged
//! verdict: kotlinc 2.5.0 reject h=54902db4faaf515c INITIALIZER_TYPE_MISMATCH@10:20
// ===== file: Shifted.kt =====
fun first(): Int {
    return 1
}

fun second() {
    val b: Boolean = "not a bool"
                  // ^^^^^^^^^^^^ K08001
}
// ===== after edit: Shifted.kt =====
fun first(): Int {
    // A longer body moves the next declaration.
    return 1000
}

fun second() {
    val b: Boolean = "not a bool"
                  // ^^^^^^^^^^^^ K08001
}
