//! tests: K07001 labeled-extension
//! verdict: kotlinc 2.5.0 reject h=a58c562abf5955e5 INITIALIZER_TYPE_MISMATCH@6:27 INITIALIZER_TYPE_MISMATCH@10:38
fun use() {
    fun String.local() {
        val text: String = this@local
        val number: Int = this@local //~ K08001
    }
    "".local()
}
fun String.top() { val number: Int = this@top } //~ K08001
