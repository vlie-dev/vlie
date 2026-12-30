//! verdict: kotlinc 2.4.20 reject h=c98f2dedddd0f47b EXPANSIVE_INHERITANCE@7:21
//! varies: type annotations on a supertype and a non-growing self-reference
@Target(AnnotationTarget.TYPE)
annotation class A

interface Base<T>
interface Expansive<T> : @A Base<Expansive<Expansive<T>>> //~ K09017
interface Fixed<T> : Base<Fixed<@A T>>
