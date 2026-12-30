//! verdict: kotlinc 2.4.20 reject h=3e7174f98253538c WRONG_MODIFIER_TARGET@6:10
//! tests: K12012 redundant-nullable-single
//! expect: none
fun a(x: String?, y: (Int)?) {}
fun b(f: (String)?.() -> Unit) {}
fun c(f: suspend (Int)?) {}
fun d(f: suspend String?.() -> Unit) {}
fun e(f: context(Int) String?.() -> Unit) {}
fun String?.ext() {}
val String?.prop: Int get() = 1
