//! expect: none
class A
class Box<U>

class Holder {
    fun <X> g(p: Box<X>, q: Box<X>) {}
    fun f(a: Box<A>, b: Box<A>) { g(a, b) }
}
