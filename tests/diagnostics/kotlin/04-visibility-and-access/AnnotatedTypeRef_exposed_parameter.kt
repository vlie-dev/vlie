//! verdict: kotlinc 2.4.20 reject h=4f7a666cc6b63685 EXPOSED_PARAMETER_TYPE@8:11
//! varies: less-visible type inside an annotated function parameter type
@Target(AnnotationTarget.TYPE)
annotation class A

class Host {
    private class Hidden
    fun h(cb: (@A Hidden) -> Unit) {} //~ K04001
}
