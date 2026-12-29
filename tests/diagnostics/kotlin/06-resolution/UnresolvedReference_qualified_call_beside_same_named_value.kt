//! verdict: kotlinc 2.4.20 accept h=2285ad1675d3213f
//! tests: K06004 qualified-call-beside-same-named-value
//! expect: none
// A value that can't take the call's receiver neither answers `xs.first()`
// nor hides the standard library's `first` extension further out, while a
// value of extension-function type is still the callee.
fun list(first: Int, xs: List<String>): String = xs.first()

fun set(first: Int, xs: Set<String>): String = xs.first()

fun keys(first: String, xs: Map<String, Int>): String = xs.keys.first()

fun lambda(first: (Int) -> Int, xs: List<String>): String = xs.first()

fun extension(length: String.() -> Int): Int = "text".length()
