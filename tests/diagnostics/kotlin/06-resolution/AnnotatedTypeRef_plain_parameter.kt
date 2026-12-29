//! verdict: kotlinc 2.4.20 reject h=7bd5c2d2513f397e UNRESOLVED_REFERENCE@6:35 UNRESOLVED_REFERENCE@8:37
//! varies: annotation on a plain parameter type
@Target(AnnotationTarget.TYPE)
annotation class A

fun unresolvedParameter(value: @A Missing3) {} //~ K06001

fun unresolvedNested(value: List<@A Missing4>) {} //~ K06001
fun clean(value: @A String) {}
