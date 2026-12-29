//! tests: K09017 direct-cycle-owned-elsewhere
@Target(AnnotationTarget.TYPE)
annotation class Ann
interface DirectAnn<T> : @Ann DirectAnn<DirectAnn<T>> //~ K13001
