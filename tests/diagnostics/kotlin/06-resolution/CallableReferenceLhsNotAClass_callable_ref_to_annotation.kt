//! verdict: kotlinc 2.4.20 reject h=24b86c584c2440e0 CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR@6:17
//! tests: K06012 callable-ref-to-annotation
annotation class Marker

fun f() {
    val ref = ::Marker
           // ^^^^^^^^ K06012
}
