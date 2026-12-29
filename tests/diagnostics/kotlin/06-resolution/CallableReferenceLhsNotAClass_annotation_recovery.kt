//! verdict: kotlinc 2.4.20 reject h=598e97ee615a292c CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR@7:21
//! tests: K06012 recovery-after-reference
annotation class Marker
class Value

fun check() {
    val invalid = ::Marker //~ K06012
    val valid = ::Value
}
