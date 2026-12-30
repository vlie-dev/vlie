interface Sink<A, B> {
    fun getSecond(): B
    fun putFirst(value: A)
    fun putSecond(value: B)
}

fun <A, B> build(block: Sink<A, B>.() -> Unit): Pair<A, B> = TODO()

fun use() {
    val result = build {
        putFirst(getSecond())
        putSecond("text")
    }
    val first = result.first
    val second = result.second
}
