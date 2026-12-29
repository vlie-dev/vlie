//! tests: K27016 report-once
//! tests: K27016 collection-literal-without-opt-in
//! tests: K27016 feature-disabled
//! language-version: 2.5
//! verdict: kotlinc 2.4.20 reject h=1e34ed1bfeda7ae2 UNSUPPORTED_ARRAY_LITERAL_OUTSIDE_OF_ANNOTATION_ERROR@11:26 UNSUPPORTED_FEATURE@11:26
annotation class Tags(val values: IntArray = [0])

@Tags([1, 2])
fun tagged() {}

fun values(): IntArray = [1, 2] //~ K27016 collection-literal-without-opt-in
