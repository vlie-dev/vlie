//! tests: K02013 missing-initializer
//! tests: K02015 abstract-with-initializer
const val missing: Int //~ K02013

abstract class Holder {
    abstract val value: Int = 1 //~ K02015
}
