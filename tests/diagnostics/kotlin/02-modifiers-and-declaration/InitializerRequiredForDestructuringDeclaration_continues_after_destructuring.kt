//! verdict: kotlinc 2.4.20 reject h=ff8fbd7a46aaa397 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@3:5 SYNTAX@3:15
fun f(): Int {
    val (a, b): Pair<Int, Int> //~ K02025 continues-after-destructuring
    return 1
}
