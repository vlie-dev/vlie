class Counter {
    var value: Int = 0
    operator fun minusAssign(n: Int): Boolean {
                                   // ^^^^^^^ K18001
        value -= n
        return false
    }
}
