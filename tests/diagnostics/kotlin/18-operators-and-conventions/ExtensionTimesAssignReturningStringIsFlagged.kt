class Counter {
    var value: Int = 0
}

operator fun Counter.timesAssign(n: Int): Boolean {
                                       // ^^^^^^^ K18001
    value *= n
    return true
}
