//! tests: K11003 pcla-nested-collection-argument
//! verdict: kotlinc 2.5.0 reject h=d9efa0d9c1533c21 ARGUMENT_TYPE_MISMATCH@6:16
fun mismatch(values: List<String>): List<String> {
    val result = buildList {
        add("text")
        addAll(flatMap { listOf(2) }) //~ K11003
        addAll(flatMap { values })
    }
    return result
}
