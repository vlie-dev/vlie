class A
class B
class C
class Pear<L, R>

class Holder {
    fun <X, Y> g(p: Pear<X, Y>, q: Pear<X, Y>) {}
    fun f(a: Pear<A, C>, b: Pear<B, C>) { g(a, b) }
                                       // ^^^^^^^ K10004
}
