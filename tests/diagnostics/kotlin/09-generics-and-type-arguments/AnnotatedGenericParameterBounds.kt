//! verdict: kotlinc 2.4.20 reject h=c8b17861e6a5485c CYCLIC_GENERIC_UPPER_BOUND@8:6 ONLY_ONE_CLASS_BOUND_ALLOWED@9:44 BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER@10:42
//! varies: type-use annotations on cyclic sibling and conflicting class bounds
@Target(AnnotationTarget.TYPE)
annotation class A

open class First
open class Second
fun <T> cycle() where T : @A T = Unit //~ K09009
fun <T> conflict() where T : @A First, T : @A Second = Unit //~ K09008
fun <T, U : @A T> additional() where U : First = Unit //~ K09011
