//! verdict: kotlinc 2.5.0 reject h=d5f221ec60e6206b UNRESOLVED_REFERENCE@6:36
//! varies: type annotation on a parameter of a function type
@Target(AnnotationTarget.TYPE)
annotation class A

fun unresolvedFunctionType(cb: (@A Missing) -> Unit) {} //~ K06001
