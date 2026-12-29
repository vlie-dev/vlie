//! verdict: kotlinc 2.4.20 reject h=2a7193831f13d881 ARGUMENT_TYPE_MISMATCH@9:40 INITIALIZER_TYPE_MISMATCH@14:20
//! tests: K10004 recovery
class A
class B
class Box<U>

class Holder {
    fun <X> g(p: Box<X>, q: Box<X>) {}
    fun f(a: Box<A>, b: Box<B>) { g(a, b) }
                               // ^^^^^^^ K10004
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
