//! verdict: kotlinc 2.4.20 reject h=d2f7a828f84f2f25 ABSTRACT_FUNCTION_IN_NON_ABSTRACT_CLASS@3:5
class Concrete {
    abstract fun f() //~ K02022 concrete-class
}
