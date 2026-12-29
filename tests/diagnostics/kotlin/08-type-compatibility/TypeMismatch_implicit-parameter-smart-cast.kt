//! tests: K08001 implicit-parameter-smart-cast
//! verdict: kotlinc 2.4.20 reject h=854556a127469d29 INITIALIZER_TYPE_MISMATCH@18:31 INITIALIZER_TYPE_MISMATCH@24:26
// A test of the implicit parameter `it` narrows it in its own lambda.
fun <T> using(input: Any?, f: (Any?) -> T): T = f(input)

val entry: String = using("") { when (it) { is String -> it; else -> throw RuntimeException() } }
val branch: String = using("") { if (it is String) it else "" }
val returned: (Int?) -> Int = l@{
    if (it != null) return@l it
    5
}
val nested: (Int?) -> Int = { using(it) { if (it is Int) it else 0 } }

val outer: (Any?) -> Unit = {
    if (it is String) {
        val text: String = it
        using(1) {
            val other: String = it //~ K08001
        }
    }
}
val negative: (Any?) -> Unit = {
    if (it !is String) {
        val text: String = it //~ K08001
    }
}
