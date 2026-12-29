//! verdict: kotlinc 2.4.20 accept h=6ea1cb59d6613cf8 REDUNDANT_NULLABLE@3:25 REDUNDANT_NULLABLE@6:30
//! tests: K12012 redundant-nullable-suspend-receiver
fun f(a: suspend String??.() -> Unit) {}
//                      ^ K12012
fun g(a: suspend String?.() -> Unit) {}
fun h(a: context(Int) String??.() -> Unit) {}
//                           ^ K12012
