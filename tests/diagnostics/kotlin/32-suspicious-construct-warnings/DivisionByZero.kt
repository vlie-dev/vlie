fun use(value: Any?) {}

fun integral(x: Int, y: Long, b: Byte, u: UInt, nx: Int?) {
    use(x / 0) //~ K32001 integral-literal-zero
    use(y / 0L) //~ K32001 integral-literal-zero
    use(b / 0) //~ K32001 integral-literal-zero
    use(u / 0u) //~ K32001 integral-literal-zero
    use(2 * (1 / 0)) //~ K32001 integral-literal-zero
    use(x / +0) //~ K32001 integral-literal-zero
    use(x / -0) //~ K32001 integral-literal-zero
    use(x / 0x0) //~ K32001 integral-literal-zero
}

fun floating(d: Double, f: Float, x: Int) {
    use(d / 0) //~ K32001 floating-point-operand
    use(1.0 / 0) //~ K32001 floating-point-operand
    use(x / 0.0) //~ K32001 floating-point-operand
    use(f / 0.0f) //~ K32001 floating-point-operand
}

fun calls(x: Int, nx: Int?) {
    use(x.div(0)) //~ K32001 explicit-call
    use(nx?.div(0)) //~ K32001 safe-call
}

fun compound(x: Int) {
    var n = x
    n /= 0 //~ K32001 compound-assignment
    use(n)
}

val topLevel = 1 / 0 //~ K32001 declaration-body

class Holder {
    val property = 1 / 0 //~ K32001 declaration-body
    val getter: Int
        get() = 1 / 0 //~ K32001 declaration-body
    fun withDefault(value: Int = 1 / 0) = value //~ K32001 declaration-body

    class Nested {
        fun run() = 1 / 0 //~ K32001 declaration-body
    }

    companion object {
        fun run() = 1 / 0 //~ K32001 declaration-body
    }
}

fun members() {
    class Local {
        fun g(a: Int) = a / 0 //~ K32001 declaration-body
    }
    val literal = object {
        fun h(a: Int) = a / 0 //~ K32001 declaration-body
    }
}

fun overflow() {
    use(1 / 99999999999999999999) //~ K00016
}
