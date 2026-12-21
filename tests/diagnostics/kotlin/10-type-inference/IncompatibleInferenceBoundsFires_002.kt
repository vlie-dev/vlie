class A
class B
class Box<U>

class Holder {
    fun <X> g(p: Box<X>, q: Box<X>, r: Box<X>) {}
    fun f(a: Box<A>, b: Box<B>) { g(a, a, b) }
                               // ^^^^^^^^^^ K10004
}
