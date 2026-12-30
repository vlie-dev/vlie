//! tests: K10006 deferred-lambda-sam-branch
//! verdict: kotlinc 2.4.20 reject h=046bb30263663900 CANNOT_INFER_VALUE_PARAMETER_TYPE@8:31 CANNOT_INFER_VALUE_PARAMETER_TYPE@8:34 UNRESOLVED_REFERENCE@8:41 UNRESOLVED_REFERENCE@8:52 CANNOT_INFER_VALUE_PARAMETER_TYPE@14:22 CANNOT_INFER_VALUE_PARAMETER_TYPE@14:25 UNRESOLVED_REFERENCE@14:32 UNRESOLVED_REFERENCE@14:43 INITIALIZER_TYPE_MISMATCH@20:31
// Branch and elvis expressions against a SAM interface do not SAM-convert a
// Kotlin lambda whose parameter types are omitted, so its parameters report
// K10006.

fun samBranch(c: Boolean, cmp: Comparator<String>) {
    val f = if (c) cmp else { p, q -> p.length - q.length }
//                            ^ K10006 cannot-infer-sam-branch-param
//                               ^ K10006 cannot-infer-sam-branch-param
}

fun samElvis(cmp: Comparator<String>?) {
    val g = cmp ?: { p, q -> p.length - q.length }
//                   ^ K10006 cannot-infer-sam-elvis-param
//                      ^ K10006 cannot-infer-sam-elvis-param
}

fun samWrongArity() {
    val c: Comparator<String> = { p -> 1 }
//                                ^ K10006 cannot-infer-sam-wrong-arity-param
}
