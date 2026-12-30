//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9b605e2b69d55559
class Builder<T>

fun <T> expectThat(v: T): Builder<T> = Builder()

fun <T : Any> Builder<T?>.isNull(): Builder<Nothing> = Builder()

class Holder<C>(var optional: C?)

fun <C> probe(h: Holder<C>) {
    expectThat(h.optional).isNull()
}
