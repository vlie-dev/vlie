//! verdict: kotlinc 2.4.20 reject h=510371fd83cb63cd ABSTRACT_PROPERTY_WITH_INITIALIZER@3:27
abstract class Base {
    abstract val x: Int = 1 //~ K02015 abstract-with-initializer
}
