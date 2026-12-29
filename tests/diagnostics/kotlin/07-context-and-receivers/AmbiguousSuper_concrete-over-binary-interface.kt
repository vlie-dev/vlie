//! tests: K07003 concrete-over-binary-interface
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e098e321f0c4192a
// A concrete source superclass method wins over an abstract method declared by
// a class-file interface (`AutoCloseable`).
open class Base { open fun close() {} }
class C : Base(), AutoCloseable {
    override fun close() { super.close() }
}
