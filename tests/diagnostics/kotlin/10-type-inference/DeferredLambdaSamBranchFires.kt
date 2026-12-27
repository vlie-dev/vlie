//! verdict: kotlinc 2.4.20 reject h=046bb30263663900 CANNOT_INFER_VALUE_PARAMETER_TYPE@7:31 CANNOT_INFER_VALUE_PARAMETER_TYPE@7:34 UNRESOLVED_REFERENCE@7:41 UNRESOLVED_REFERENCE@7:52 CANNOT_INFER_VALUE_PARAMETER_TYPE@13:22 CANNOT_INFER_VALUE_PARAMETER_TYPE@13:25 UNRESOLVED_REFERENCE@13:32 UNRESOLVED_REFERENCE@13:43 INITIALIZER_TYPE_MISMATCH@19:31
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
