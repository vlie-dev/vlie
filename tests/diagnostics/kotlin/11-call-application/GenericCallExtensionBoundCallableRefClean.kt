//! tests: K11003 generic-call-extension-bound-callable-ref
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=896e52b827abdd3d
class Symbol(val name: String)

fun collect(seq: Sequence<Symbol>, seen: MutableSet<Symbol>): Sequence<Symbol> {
    return seq.also(seen::addAll)
}

fun <T> forward(items: List<T>, sink: MutableList<T>): List<T> {
    return items.also(sink::addAll)
}
