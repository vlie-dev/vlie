//! verdict: kotlinc 2.4.20 reject h=a58c562abf5955e5 INITIALIZER_TYPE_MISMATCH@5:25 INITIALIZER_TYPE_MISMATCH@9:36
fun use() {
    fun String.local() {
        val text: String = this@local
        val number: Int = this@local //~ K08001
    }
    "".local()
}
fun String.top() { val number: Int = this@top } //~ K08001
