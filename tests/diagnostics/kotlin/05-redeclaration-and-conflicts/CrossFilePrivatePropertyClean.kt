//! expect: none
//! tests: K05001 cross-file-private-properties
//! verdict: kotlinc 2.4.20 accept h=8edd6ff6aedb3c61
// ===== file: First.kt =====
package p

private val x = 1
// ===== file: Second.kt =====
package p

private val x = 2
