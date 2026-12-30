//! verdict: kotlinc 2.4.20 accept h=b1440b43831d3730
//! tests: K06004 implicit-string-repeat
//! expect: none
fun String.twice(): String = repeat(2)
