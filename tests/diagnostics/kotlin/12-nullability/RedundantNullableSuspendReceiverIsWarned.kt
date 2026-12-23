fun f(a: suspend String??.() -> Unit) {}
//                      ^ K12012
fun g(a: suspend String?.() -> Unit) {}
fun h(a: context(Int) String??.() -> Unit) {}
//                           ^ K12012
