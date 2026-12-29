//! verdict: kotlinc 2.4.20 reject h=d35d344bd8b2aaea INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@3:5 SYNTAX@3:15
fun f() {
    val (a, b): Pair<Int, Int> //~ K02025 missing-initializer
}
