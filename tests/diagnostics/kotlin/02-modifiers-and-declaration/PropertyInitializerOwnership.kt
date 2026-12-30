//! tests: K02013 missing-initializer
//! tests: K02015 abstract-with-initializer
//! verdict: kotlinc 2.5.0 reject h=314cc3e9b64f18c8 CONST_VAL_WITHOUT_INITIALIZER@4:1 MUST_BE_INITIALIZED@4:7 ABSTRACT_PROPERTY_WITH_INITIALIZER@7:31
const val missing: Int //~ K02013

abstract class Holder {
    abstract val value: Int = 1 //~ K02015
}
