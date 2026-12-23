//! tests: K32001 non-kotlin-callee-or-non-zero-divisor
//! expect: none
val zero = 0
const val CONST_ZERO = 0

class Money {
    operator fun div(n: Int): Int = n
    operator fun rem(n: Int): Long = 1L
    fun mod(n: Int): Int = n
}

fun use(value: Any?) {}

fun clean(x: Int, money: Money, maybe: Money?) {
    use(x % 0)
    use(x.rem(0))
    use(x.mod(0))
    use(x.floorDiv(0))
    use(money / 0)
    use(money % 0)
    use(money.mod(0))
    use(maybe?.div(0))
    use(x / zero)
    use(x / CONST_ZERO)
    use(x / 2)
    use(0 / x)
    use(x / (1 - 1))
    use(x.div(zero))
    var n = x
    n %= 0
    use(n)
}
