//! verdict: kotlinc 2.4.20 accept h=23a4f10abd8be37e
//! tests: K11002 unknown-receiver-member-call
//! expect: none
val START = Regex("^\\s*")

fun firstMatch(text: String): Int? = START.find(text)?.range?.first

fun matchesAll(text: String): Boolean = START.matches(text)
