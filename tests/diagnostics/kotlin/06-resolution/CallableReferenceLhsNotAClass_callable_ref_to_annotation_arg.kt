//! verdict: kotlinc 2.4.20 reject h=afd039bab12ed6e6 CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR@8:12
//! tests: K06012 callable-ref-to-annotation-arg
annotation class Deprecated2

fun take(r: () -> Any) {}

fun f() {
    take(::Deprecated2)
      // ^^^^^^^^^^^^^ K06012
}
