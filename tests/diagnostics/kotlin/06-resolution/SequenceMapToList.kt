//! expect: none
fun f(s: Sequence<Int>) = s.map { it + 1 }.toList()
