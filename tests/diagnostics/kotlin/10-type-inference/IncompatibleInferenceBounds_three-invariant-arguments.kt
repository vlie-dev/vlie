//! verdict: kotlinc 2.4.20 reject h=6a11ffa02ffdfa77 ARGUMENT_TYPE_MISMATCH@9:43
//! tests: K10004 three-invariant-arguments
class A
class B
class Box<U>

class Holder {
    fun <X> g(p: Box<X>, q: Box<X>, r: Box<X>) {}
    fun f(a: Box<A>, b: Box<B>) { g(a, a, b) }
                               // ^^^^^^^^^^ K10004
}
