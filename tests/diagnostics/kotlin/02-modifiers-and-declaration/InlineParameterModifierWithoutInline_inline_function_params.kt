//! verdict: kotlinc 2.4.20 accept h=76f649da6aa7b473
//! tests: K02029 inline-function-params
//! expect: none
inline fun runIt(noinline block: () -> Unit, crossinline after: () -> Unit) {
    block()
    after()
}
