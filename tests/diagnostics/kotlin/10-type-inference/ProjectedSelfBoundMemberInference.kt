//! tests: K10003 projected-self-bound-member-inference
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=7b6a3ea3424acd70
interface Self<G : Self<G>> {
    fun <T : G> element(): T
    fun <T : G> collect(vararg values: T)
}
interface Sink<in G : Sink<G>> {
    fun <T : G> element(): T
    fun <T : G> collect(vararg values: T)
}
fun direct(receiver: Sink<*>) {
    val inferred = receiver.element()
    receiver.collect()
    inferred.collect()
}
fun implicit(receiver: Self<*>) = with(receiver) {
    val inferred = element()
    collect()
    inferred.collect()
}
