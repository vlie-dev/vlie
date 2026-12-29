//! verdict: kotlinc 2.4.20 accept h=1611c4d35c9c8070
//! expect: none
//! tests: K10003 invoked-value-parameter
// The type parameter `R` of a key occurs in none of its constructor's
// parameters. The parameter type of the `invoke` that takes the key gives it.
interface Handled<in F, out R> {
    operator fun invoke(f: F): R
}

class Handler<F, in K : Handled<F, R>, out R>(val f: F) {
    operator fun invoke(k: K): R = k(f)
}

class Key1<out A, R>(val a: A) : Handled<(A) -> R, R> {
    override fun invoke(f: (A) -> R) = f(a)
}

class Key2<out A, out B, R>(val a: A, val b: B) : Handled<(A, B) -> R, R> {
    override fun invoke(f: (A, B) -> R) = f(a, b)
}

class Key3<out A, out B, out C, R>(val a: A, val b: B, val c: C) : Handled<(A, B, C) -> R, R> {
    override fun invoke(f: (A, B, C) -> R) = f(a, b, c)
}

fun <A, R> ((A) -> R).remembered(): (A) -> R = object : (A) -> R {
    private val m = Handler<((A) -> R), Key1<A, R>, R>(this@remembered)
    override fun invoke(a: A) = m(Key1(a))
}

fun <A, B, R> ((A, B) -> R).remembered(): (A, B) -> R = object : (A, B) -> R {
    private val m = Handler<((A, B) -> R), Key2<A, B, R>, R>(this@remembered)
    override fun invoke(a: A, b: B) = m(Key2(a, b))
}

fun <A, B, C, R> ((A, B, C) -> R).remembered(): (A, B, C) -> R = object : (A, B, C) -> R {
    private val m = Handler<((A, B, C) -> R), Key3<A, B, C, R>, R>(this@remembered)
    override fun invoke(a: A, b: B, c: C) = m(Key3(a, b, c))
}
