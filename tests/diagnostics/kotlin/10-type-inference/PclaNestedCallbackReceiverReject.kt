//! tests: K11003 pcla-nested-callback-input-fixed
//! tests: K06004 pcla-nested-callback-input-before-late-bounds
//! tests: K06004 known-callback-top-member
//! verdict: kotlinc 2.5.0 reject h=7e60cc84bb7982a5 ARGUMENT_TYPE_MISMATCH@16:13 UNRESOLVED_REFERENCE@24:34 UNRESOLVED_REFERENCE@30:30 UNRESOLVED_REFERENCE@31:42 UNRESOLVED_REFERENCE@32:32
//! types: recorded
interface Slot<T> { fun get(): T; fun put(value: T) }
fun <T> build(action: suspend Slot<T>.() -> Unit): T = TODO()
fun <T> withReceiver(value: T, action: T.() -> Unit) {}
fun <T> withArgument(value: T, action: (T) -> Unit) {}
interface Base { val a: Int }
class Derived(override val a: Int, val b: Int) : Base
fun fixed(base: Base, derived: Derived) {
    val result = build {
        put(derived)
        withReceiver(get()) { a + b }
        put(base) //~ K11003
    }
    println(result.b)
}
fun requiresAny(value: Any) {}
fun noLateRefinement() {
    build {
        requiresAny(get())
        withArgument(get()) { it.length } //~ K06004
        put("text")
    }.length
}

fun ordinaryCallbacks(value: Any) {
    withArgument(value) { it.length } //~ K06004
    withArgument(value) { named -> named.length } //~ K06004
    withReceiver(value) { this.length } //~ K06004
    withArgument(value) { if (it is String) it.length }
    withArgument(value) { named -> if (named is String) named.length }
    withReceiver(value) { if (this is String) this.length }
}
