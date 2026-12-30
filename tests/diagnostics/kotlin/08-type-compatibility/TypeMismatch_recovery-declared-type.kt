//! verdict: kotlinc 2.4.20 reject h=abd27b549c61934f INITIALIZER_TYPE_MISMATCH@4:16
//! tests: K08001 recovery-declared-type
fun use() {
    val n: Int = "text" //~ K08001
    val copy: Int = n
    val text: String = n.toString()
}
