//! verdict: kotlinc 2.4.20 reject h=f6830fb008ef8839 UNSUPPORTED_ARRAY_LITERAL_OUTSIDE_OF_ANNOTATION_ERROR@7:26 UNSUPPORTED_FEATURE@7:26
annotation class Tags(val values: IntArray = [0])

@Tags([1, 2])
fun tagged() {}

fun values(): IntArray = [1, 2] //~ K27016 collection-literal-without-opt-in
