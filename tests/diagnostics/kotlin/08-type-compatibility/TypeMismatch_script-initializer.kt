//! verdict: kotlinc 2.4.20 reject h=99aa2483a0d2d81c INITIALIZER_TYPE_MISMATCH@4:22
// ===== file: retry.kts =====
fun retry() {
    val retries: Int = "three" //~ K08001 script-initializer
}
