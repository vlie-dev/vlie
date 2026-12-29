//! tests: K10003 postponed-atom-partial-instantiation
//! verdict: kotlinc 2.4.20 reject h=baa3b4ffd5753103 CANNOT_INFER_PARAMETER_TYPE@6:18 CANNOT_INFER_PARAMETER_TYPE@6:25
fun <T, U> make(): Pair<T, U> = TODO()
fun <T, U> accept(items: Pair<T, U>, item: () -> T): T = item()
fun test() {
    val result = accept(make()) { "text" }
    //~^ K10003
    //~^^ K10003
}
