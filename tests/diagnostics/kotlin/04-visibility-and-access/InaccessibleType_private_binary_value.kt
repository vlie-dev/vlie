//! verdict: kotlinc 2.4.20 reject h=0c0423435c0c694f INVISIBLE_REFERENCE@3:43
//! tests: K04004 private-binary-value
private fun use() = java.util.Collections.EmptyList::class //~ K04004
