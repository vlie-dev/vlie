fun useDeclaredVariables() {
    val (a, b)
    a
    b
}

fun delegatedDestructuring() {
    val (c, d) by lazy { listOf(1, 2) }
}

val (B & Any).realReceiver: Int
    get() = 0
