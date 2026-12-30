//! verdict: kotlinc 2.4.20 accept h=a36783c07e5bd7f4
//! tests: K06004 callable-reference-inferred-receiver
//! expect: none
fun references() = listOf(1).map { it::toString }
