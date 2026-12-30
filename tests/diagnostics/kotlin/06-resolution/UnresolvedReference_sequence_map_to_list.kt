//! tests: K06004 sequence-map-to-list
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=43a9f67812ddb505
fun f(s: Sequence<Int>) = s.map { it + 1 }.toList()
