//! verdict: kotlinc 2.4.20 accept h=d569f6f07b42f654
//! tests: K10004 consistent-invariant-arguments
//! expect: none
class A
class Box<U>

class Holder {
    fun <X> g(p: Box<X>, q: Box<X>) {}
    fun f(a: Box<A>, b: Box<A>) { g(a, b) }
}
