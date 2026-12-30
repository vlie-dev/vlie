//! verdict: kotlinc 2.5.0 accept h=bff1c4143555d06b
//! tests: K10003 char-literal-in-script
//! expect: none
// ===== file: code.kts =====
fun f(): Int = 'c'.code
