//! tests: K14007 implementing-class
//! expect: none
fun interface Sink { fun accept(value: Int) }
class Target : Sink {
    override fun accept(value: Int) {}
}
