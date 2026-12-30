//! tests: K10003 branch-pair-empty-list
//! verdict: kotlinc 2.4.20 accept h=c7a59781d2204cb1
//! expect: none
// The `emptyList()` inside one branch's `Pair` takes its element type from the
// `Pair` of another branch, so the joined second component is a `List` and its
// members resolve, through a destructured component and through `second`.
fun destructured(flag: Boolean, names: List<String>): Boolean {
    val (label, rest) = if (flag) Pair("none", emptyList()) else Pair("some", names)
    println(label)
    return rest.isEmpty()
}

fun nestedBranches(count: Int, names: List<String>): Boolean {
    val (label, rest) =
        if (count == 0) {
            Pair("none", emptyList())
        } else {
            when (count) {
                1 -> Pair("some", names)
                else -> Pair("other", emptyList())
            }
        }
    println(label)
    return rest.isEmpty()
}

fun property(flag: Boolean, names: List<String>): Boolean {
    val pair = if (flag) Pair("none", emptyList()) else Pair("some", names)
    return pair.second.isEmpty()
}
