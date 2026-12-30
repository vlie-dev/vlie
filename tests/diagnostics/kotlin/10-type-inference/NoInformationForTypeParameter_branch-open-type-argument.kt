//! tests: K10003 branch-open-type-argument
//! verdict: kotlinc 2.4.20 reject h=c8a6d0f2f0f2b693 UNRESOLVED_REFERENCE@8:26 UNRESOLVED_REFERENCE@10:25 UNRESOLVED_REFERENCE@20:25 UNRESOLVED_REFERENCE@22:18 UNRESOLVED_REFERENCE@24:18 UNRESOLVED_REFERENCE@31:26
// A branch that leaves a type argument open takes it from the other branches,
// whatever builds it: a constructor or a function, in an `if`, a `when` or
// after `?:`, and whichever branch comes first.
fun constructors(flag: Boolean, names: List<String>) {
    val first = if (flag) Pair("none", emptyList()) else Pair("some", names)
    first.second.first().missing() //~ K06004 open-argument-from-other-branch
    val last = if (flag) Pair("some", names) else Pair("none", emptyList())
    last.second.first().missing() //~ K06004 open-argument-from-other-branch
}

fun functions(count: Int, names: List<String>, given: List<String>?) {
    val pair =
        when (count) {
            0 -> "none" to emptyList()
            1 -> "one" to emptyList()
            else -> "some" to names
        }
    pair.second.first().missing() //~ K06004 open-argument-from-other-branch
    val list = if (count == 0) emptyList() else names
    list.first().missing() //~ K06004 open-argument-from-other-branch
    val kept = given ?: emptyList()
    kept.first().missing() //~ K06004 open-argument-from-other-branch
}

class Entry<A, B>(val key: A, val values: B)

fun ownClass(flag: Boolean, names: Set<String>): Int {
    val entry = if (flag) Entry(1, emptySet()) else Entry(2, names)
    entry.values.first().missing() //~ K06004 open-argument-from-other-branch
    return entry.values.size + entry.key
}
