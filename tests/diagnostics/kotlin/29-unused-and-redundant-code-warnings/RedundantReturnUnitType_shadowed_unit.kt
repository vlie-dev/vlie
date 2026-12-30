//! options: -Wextra
//! tests: K29005 shadowed-unit
//! expect: none
class Holder<Unit> {
    fun identity(value: Unit): Unit {
        return value
    }
}

fun <`Unit`> escaped(value: `Unit`): `Unit` {
    return value
}

fun <Unit> outer(value: Unit): Unit {
    fun nested(input: Unit): Unit {
        return input
    }
    return value
}

fun <Unit> dnnUnit(x: Unit & Any): Unit & Any {
    return x
}
