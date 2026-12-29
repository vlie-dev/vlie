//! verdict: kotlinc 2.4.20 accept h=4a5f58ac5dead36a
//! tests: K06004 resolved-call
//! expect: none
fun helper(): Int = 1

fun compute(): Int = helper()
