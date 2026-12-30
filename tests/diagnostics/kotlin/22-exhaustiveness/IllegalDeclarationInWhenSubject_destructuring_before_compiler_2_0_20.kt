//! language-version: 2.0
//! kotlin-compiler: 2.0.10
//! expect: none
//! verdict: kotlinc 2.0.10 accept h=6ff12210f0501de9
// This compiler takes any destructured subject, a `var` too.
fun first(pair: Pair<Int, Int>): Int = when (val (a, _) = pair) {
    else -> 0
}
fun variable(pair: Pair<Int, Int>): Int = when (var (a, _) = pair) {
    else -> 0
}
