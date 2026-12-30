//! verdict: kotlinc 2.4.20 reject h=ad6ff09c2d323e83 ABSTRACT_PROPERTY_IN_NON_ABSTRACT_CLASS@3:5
class Concrete {
    abstract val x: Int //~ K02019 continues-after-abstract
    val ok: Int = 1
}
