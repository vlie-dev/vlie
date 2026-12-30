//! tests: K06004 pcla-nested-callback-input-before-late-bounds
//! verdict: kotlinc 2.5.0 reject h=b1d9a98cb8b7687b UNRESOLVED_REFERENCE@12:18 UNRESOLVED_REFERENCE@20:46
interface Slot<T> { fun get(): T; fun put(value: T) }
fun <T> build(action: suspend Slot<T>.() -> Unit): T = TODO()
fun <T> withArgument(value: T, action: (T) -> Unit) {}
fun requiresAny(value: Any) {}
fun forwarded() {
    build {
        requiresAny(get())
        withArgument(get()) {
            val copy = it
            copy.length //~ K06004
        }
        put("text")
    }.length
}
fun explicit() {
    build {
        requiresAny(get())
        withArgument(get()) { named -> named.length } //~ K06004
        put("text")
    }.length
}
