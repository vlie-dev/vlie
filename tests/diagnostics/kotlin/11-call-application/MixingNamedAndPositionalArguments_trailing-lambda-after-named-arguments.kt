//! verdict: kotlinc 2.4.20 accept h=e27b8d1d630790b7
//! tests: K11007 trailing-lambda-after-named-arguments
//! expect: none
// A trailing lambda is written after the parentheses and passed to the last
// parameter, so it is no positional argument after named ones.
fun join(xs: List<String>, separator: String = ",", transform: (String) -> String): String =
    xs.joinToString(separator) { transform(it) }
fun named(xs: List<String>): String = join(xs, separator = "_") { it.uppercase() }
class Outer {
    class Nested {
        fun library(xs: List<String>): String = xs.joinToString(separator = "_") { it.uppercase() }
    }
}
