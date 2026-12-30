//! verdict: kotlinc 2.4.20 reject h=fd71c526699d5f2d UNRESOLVED_REFERENCE@8:21
//! tests: K09015 continues-after-companion-receiver
@Target(AnnotationTarget.TYPE)
annotation class Marker

class Box<T> {
    companion object {
        fun @Marker T.extFun() {} //~ K09015 annotated-receiver
        fun String.validExt(): String = this
    }
}
