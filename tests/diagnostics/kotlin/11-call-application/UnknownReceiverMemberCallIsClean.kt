//! expect: none
val START = Regex("^\\s*")

fun firstMatch(text: String): Int? = START.find(text)?.range?.first

fun matchesAll(text: String): Boolean = START.matches(text)
