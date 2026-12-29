//! verdict: kotlinc 2.4.20 reject h=c7cb1b6de449e841 ARGUMENT_TYPE_MISMATCH@9:40
//! tests: K10004 inconsistent-invariant-arguments
class A
class B
class Box<U>

class Holder {
    fun <X> g(p: Box<X>, q: Box<X>) {}
    fun f(a: Box<A>, b: Box<B>) { g(a, b) }
                               // ^^^^^^^ K10004
}
