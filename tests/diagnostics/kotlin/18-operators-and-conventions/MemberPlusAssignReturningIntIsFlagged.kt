class Counter {
    var value: Int = 0
    operator fun plusAssign(n: Int): Int {
                                  // ^^^ K18001
        value += n
        return value
    }
}
