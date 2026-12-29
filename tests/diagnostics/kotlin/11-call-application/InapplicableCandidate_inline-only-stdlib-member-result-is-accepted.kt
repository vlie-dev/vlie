//! verdict: kotlinc 2.4.20 accept h=3fcce5aa15951c63
//! tests: K11003 inline-only-stdlib-member-result-is-accepted
//! expect: none
fun take(s: String?) {}

fun g(r: Result<String>) = take(r.getOrNull())
