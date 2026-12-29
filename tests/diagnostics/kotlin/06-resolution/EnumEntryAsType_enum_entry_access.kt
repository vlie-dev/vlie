//! verdict: kotlinc 2.4.20 accept h=79eaaa77187c03d8
//! tests: K06003 enum-entry-access
//! expect: none
enum class E { A, B }

fun pick(): E = E.A
