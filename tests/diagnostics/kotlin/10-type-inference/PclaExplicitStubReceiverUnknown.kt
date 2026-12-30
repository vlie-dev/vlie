//! tests: K10008 pcla-unknown-member
//! tests: K06004 pcla-unfixed-missing-member
//! verdict: kotlinc 2.5.0 reject h=df72f18b623f7b4f UNRESOLVED_REFERENCE@8:15
interface Source<T> { fun get(): T; fun put(value: T) }
fun <T> build(block: Source<T>.() -> Unit): T = TODO()
fun test() {
    build {
        get().absent() //~ K06004
        put("text")
        get().length
    }
}
