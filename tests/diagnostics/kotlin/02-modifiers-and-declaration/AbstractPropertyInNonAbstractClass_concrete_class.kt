//! verdict: kotlinc 2.4.20 reject h=945743582a4df018 ABSTRACT_PROPERTY_IN_NON_ABSTRACT_CLASS@3:5
class Concrete {
    abstract val x: Int //~ K02019 concrete-class
}
