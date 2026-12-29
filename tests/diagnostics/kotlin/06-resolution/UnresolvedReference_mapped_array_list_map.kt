//! verdict: kotlinc 2.4.20 accept h=a158e9b39e67fc75
//! tests: K06004 mapped-array-list-map
//! expect: none
fun sizes(xs: java.util.ArrayList<String>): List<Int> = xs.map { it.length }
