//! verdict: kotlinc 2.5.0 accept h=d2a1dd3c4639b31f
//! tests: K06004 pcla-related-variables-resolve-member
//! expect: none
interface RelatedSink<A, B> {
    fun first(): A
    fun second(): B
    fun putFirst(value: A)
    fun putSecond(value: B)
    fun firstList(): MutableList<A>
    fun invariantSecond(value: MutableList<B>)
    fun invariantFirst(value: MutableList<A>)
}

fun <A, B> related(block: RelatedSink<A, B>.() -> Unit): Pair<A, B> = TODO()
fun consumeText(value: CharSequence) {}
fun consumeAny(value: Any?) {}

fun relatedLowerBounds(): Int {
    val result = related {
        putFirst(second())
        putSecond("text")
    }
    return result.first.length + result.second.length
}

fun relatedEquality(values: MutableList<String>): Int {
    val result = related {
        invariantFirst(values)
        putSecond(first())
    }
    return result.first.length + result.second.length
}

fun relatedUpperBound(): Int {
    val result = related {
        consumeText(first())
        putFirst(second())
        consumeAny(second())
    }
    return result.first.length + result.second.length
}

fun relatedInvariant(): Int {
    val result = related {
        invariantSecond(firstList())
        putFirst("text")
    }
    return result.first.length + result.second.length
}
