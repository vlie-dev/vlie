//! verdict: kotlinc 2.4.20 reject h=396843ae0c5c55f5 ARGUMENT_TYPE_MISMATCH@10:48
//! tests: K10004 one-of-two-variables-inconsistent
class A
class B
class C
class Pear<L, R>

class Holder {
    fun <X, Y> g(p: Pear<X, Y>, q: Pear<X, Y>) {}
    fun f(a: Pear<A, C>, b: Pear<B, C>) { g(a, b) }
                                       // ^^^^^^^ K10004
}
