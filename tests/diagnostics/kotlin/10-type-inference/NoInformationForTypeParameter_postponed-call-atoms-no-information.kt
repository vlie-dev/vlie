//! tests: K10003 postponed-call-atoms-no-information
//! verdict: kotlinc 2.4.20 reject h=e9a17f55125712d9 CANNOT_INFER_PARAMETER_TYPE@6:5 CANNOT_INFER_PARAMETER_TYPE@6:13
fun <T> fresh(): MutableList<T> = mutableListOf()
fun <T> consume(items: MutableList<T>, action: () -> Unit) { action() }
fun test() {
    consume(fresh()) { }
    //~^ K10003
    //~^^ K10003
}
