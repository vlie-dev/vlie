//! verdict: kotlinc 2.4.20 reject h=66ec375eee694328 ABSTRACT_PROPERTY_WITH_INITIALIZER@3:27
abstract class Base {
    abstract val x: Int = 1 //~ K02015 continues-after-initializer
    val ok: Int = 2
}
