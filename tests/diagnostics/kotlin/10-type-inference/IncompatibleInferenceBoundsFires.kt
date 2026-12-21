class A
class B
class Box<U>

class Holder {
    fun <X> g(p: Box<X>, q: Box<X>) {}
    fun f(a: Box<A>, b: Box<B>) { g(a, b) }
                               // ^^^^^^^ K10004
}
