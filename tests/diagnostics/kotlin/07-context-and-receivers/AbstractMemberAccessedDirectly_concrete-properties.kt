//! verdict: kotlinc 2.4.20 accept h=7ebedd9c03667568
//! tests: K07005 concrete-property
//! expect: none
open class Base { open var p: Int = 0 }
class Derived : Base() {
    override var p: Int
        get() = super.p
        set(value) { super.p = value }
}
