//! verdict: kotlinc 2.4.20 accept h=c35a856a6f0c8fdd
//! tests: K12012 redundant-nullable-single
//! expect: none
fun a(x: String?, y: (Int)?) {}
fun b(f: (String)?.() -> Unit) {}
fun c(f: (suspend () -> Unit)?) {}
fun d(f: suspend String?.() -> Unit) {}
fun e(f: context(Int) String?.() -> Unit) {}
fun String?.ext() {}
val String?.prop: Int get() = 1
