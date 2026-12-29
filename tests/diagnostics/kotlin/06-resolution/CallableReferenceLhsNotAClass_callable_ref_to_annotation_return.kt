//! verdict: kotlinc 2.4.20 reject h=56398d88b860bc13 CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR@6:14
//! tests: K06012 callable-ref-to-annotation-return
annotation class Inject

fun make(): () -> Any {
    return ::Inject
        // ^^^^^^^^ K06012
}
