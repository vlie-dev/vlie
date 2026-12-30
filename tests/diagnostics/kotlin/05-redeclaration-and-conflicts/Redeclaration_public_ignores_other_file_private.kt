//! expect: none
//! tests: K05001 public-ignores-other-file-private
//! verdict: kotlinc 2.4.20 reject h=751d9318bdde037a REDECLARATION@7:13
// ===== file: First.kt =====
package p

private val x = 1
// ===== file: Second.kt =====
package p

val x = 2
