//! verdict: kotlinc 2.4.20 reject h=7d997edb1e2dfaf3 EXPOSED_PARAMETER_TYPE@8:7 INVISIBLE_REFERENCE@8:20
//! varies: inaccessible qualified type inside an annotated function parameter type
@Target(AnnotationTarget.TYPE)
annotation class A

class Host { private class Hidden }

fun h(cb: (@A Host.Hidden) -> Unit) {} //~ K04001
//~^ K04004
