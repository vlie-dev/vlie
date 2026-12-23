//! expect: none
fun a(x: String?, y: (Int)?) {}
fun b(f: (String)?.() -> Unit) {}
fun c(f: suspend (Int)?) {}
fun d(f: suspend String?.() -> Unit) {}
fun e(f: context(Int) String?.() -> Unit) {}
fun String?.ext() {}
val String?.prop: Int get() = 1
