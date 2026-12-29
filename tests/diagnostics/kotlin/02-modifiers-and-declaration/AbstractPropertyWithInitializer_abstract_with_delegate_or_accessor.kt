//! verdict: kotlinc 2.4.20 reject h=4fa8726fcf70cf32 ABSTRACT_DELEGATED_PROPERTY@3:36 ABSTRACT_PROPERTY_WITH_GETTER@5:34 ABSTRACT_PROPERTY_WITH_SETTER@6:34
abstract class Base {
    abstract val delegated: Int by lazy { 1 } //~ K02015 abstract-with-delegate-or-accessor
    //~^ K16008
    abstract val withGetter: Int get() = 1 //~ K02015 abstract-with-delegate-or-accessor
    abstract var withSetter: Int set(v) {} //~ K02015 abstract-with-delegate-or-accessor
}
