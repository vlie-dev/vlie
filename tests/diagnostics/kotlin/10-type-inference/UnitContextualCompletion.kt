//! tests: K10003 unit-contextual-completion
//! tests: K10005 unit-contextual-completion
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=b91cc69887b4372f FINAL_UPPER_BOUND@6:10 UNUSED_EXPRESSION@7:24
fun <T> materialize(): T = TODO()
fun <U : Unit> fork(task: () -> U) {}
fun bounded() { fork { 42 }; fork { materialize() } }
fun nested(): Unit = run { run { materialize() } }
fun labeled(): Unit = run outer@{ run { return@outer materialize() } }
fun earlyReturn(flag: Boolean) = run {
    if (flag) return@run
    materialize<String>()
}
fun earlyGeneric(flag: Boolean) = run {
    if (flag) return@run
    materialize()
}
fun verify() {
    val a: Unit = earlyReturn(false)
    val b: Unit = earlyGeneric(false)
}
