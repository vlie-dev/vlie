//! tests: K06004 pcla-value-parameter-inferred-receiver
//! verdict: kotlinc 2.5.0 reject h=c56351d31b1c91cd UNRESOLVED_REFERENCE@9:19 UNRESOLVED_REFERENCE@15:19
interface Sink<T> {
    fun put(value: T)
}
fun <T> collect(block: (Sink<T>) -> Unit): T = TODO()
fun wrongMember(): Int {
    val result = collect { owner -> owner.put(1) }
    return result.length //~ K06004
}
fun interface Action<T> { fun accept(sink: Sink<T>) }
fun <T> collectSam(action: Action<T>): T = TODO()
fun wrongSamMember(): Int {
    val result = collectSam { it.put(1) }
    return result.length //~ K06004
}
