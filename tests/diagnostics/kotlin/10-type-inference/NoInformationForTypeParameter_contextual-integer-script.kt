//! verdict: kotlinc 2.4.20 accept h=2cc31d6de53447d4
//! tests: K10003 contextual-integer-script
//! expect: none
// ===== file: contextual.kts =====
fun consume(n: Long) { val copy: Long = n }
fun result(): Long { return 12 }
consume(12)
consume(result())
