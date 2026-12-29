//! verdict: kotlinc 2.4.20 accept h=5bb0d90aab120f8e
//! tests: K00028 nested-expression
//! expect: none
val a = "${if (true) "${1}" else "x"}"
