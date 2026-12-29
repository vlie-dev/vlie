//! verdict: kotlinc 2.4.20 reject h=cbd2cf0cfaf3249e ABSTRACT_SUPER_CALL@11:39 ABSTRACT_SUPER_CALL@14:28 ABSTRACT_SUPER_CALL@15:49
//! tests: K07005 abstract-property-read
//! tests: K07005 abstract-property-write
abstract class Base {
    abstract val p: Int
    abstract var q: Int
}
abstract class Mid : Base()
interface Contract { val r: Int }
abstract class Derived : Mid(), Contract {
    override val p: Int get() = super.p //~ K07005
    override var q: Int
        get() = 0
        set(value) { super.q = value } //~ K07005
    override val r: Int get() = super<Contract>.r //~ K07005
}
