//! verdict: kotlinc 2.4.20 reject h=5a2f3c0657d4d243 CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR@4:23
//! tests: K06012 binary-annotation
fun broken() {
    val reference = ::Deprecated //~ K06012
}
