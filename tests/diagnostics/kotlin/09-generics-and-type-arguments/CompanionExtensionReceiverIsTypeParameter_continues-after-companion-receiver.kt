//! tests: K09015 continues-after-companion-receiver
@Target(AnnotationTarget.TYPE)
annotation class Marker

class Box<T> {
    companion object {
        fun @Marker T.extFun() {} //~ K09015 annotated-receiver
        fun String.validExt(): String = this
    }
}
