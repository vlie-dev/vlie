//! expect: none
// ===== file: contextual.kts =====
fun consume(n: Long) { val copy: Long = n }
fun result(): Long { return 12 }
consume(12)
consume(result())
