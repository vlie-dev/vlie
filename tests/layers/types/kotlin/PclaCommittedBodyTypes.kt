fun independent() {
    val result = buildList {
        add("x")
        val lengths = map { it.length }
        val pair = Pair(first(), 1)
        println(lengths)
        println(pair)
    }
}
