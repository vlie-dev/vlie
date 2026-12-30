//! verdict: kotlinc 2.5.0 reject h=c64fbaf870d63717 UNRESOLVED_REFERENCE@16:25
//! tests: K06004 pcla-related-variables-wrong-member
interface RelatedSink<A, B> {
    fun second(): B
    fun putFirst(value: A)
    fun putSecond(value: B)
}

fun <A, B> related(block: RelatedSink<A, B>.() -> Unit): Pair<A, B> = TODO()

fun wrongMember(): Int {
    val result = related {
        putFirst(second())
        putSecond(1)
    }
    return result.first.length
    //     ^^^^^^^^^^^^^^^^^^^ K06004
}
