//! language-version: 2.0
//! kotlin-compiler: 2.0.10
//! tests: K02025 missing-initializer
//! verdict: kotlinc 2.0.10 reject h=906a3fc51933e0b9 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@7:50 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@10:28
// This compiler takes a destructured subject, which needs an initializer as
// any destructuring declaration does.
fun delegated(pair: Pair<Int, Int>): Int = when (val (a, _) by lazy { pair }) { //~ K02025 missing-initializer
    else -> 0
}
fun missing(): Int = when (val (a, _)) { //~ K02025 missing-initializer
    else -> 0
}
