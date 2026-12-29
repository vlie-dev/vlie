//! verdict: kotlinc 2.4.20 accept h=ffa8dee7f9e4900a
//! tests: K12004 infer-null-safety
//! expect: none
fun nullable(): String? = null

fun nonNull(): String = "hello"

fun nullCoalesce(x: String?): String = x ?: "default"

fun smartCast(x: Any?): Int {
    if (x is Int) {
        return x
    }
    return 0
}
