//! verdict: kotlinc 2.5.0 reject h=dde2b1878dd8eef0 UNRESOLVED_REFERENCE@23:19 UNRESOLVED_REFERENCE@29:19 UNRESOLVED_REFERENCE@38:19 UNRESOLVED_REFERENCE@48:19 UNRESOLVED_REFERENCE@58:19 UNRESOLVED_REFERENCE@77:19 UNRESOLVED_REFERENCE@86:19
//! tests: K06004 pcla-related-variables-wrong-member
//! varies: builder body constructs
interface BodySink<T> {
    fun get(): T
    fun put(value: T)
}

fun <T> bodyBuild(block: BodySink<T>.() -> Unit): T = TODO()
fun <T> bodyPair(first: BodySink<T>.() -> Unit, second: BodySink<T>.() -> Unit): T = TODO()
fun <T> bodyReturn(block: BodySink<T>.() -> T): T = TODO()
fun <T> BodySink<T>.send(value: T) = put(value)
fun <T> identity(value: T): T = value

fun crossLevel(): Int {
    val result = bodyBuild {
        val outer = get()
        put(bodyBuild {
            put(outer)
            put(1)
        })
    }
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}

fun several(): Int {
    val result = bodyPair({ put(1) }, { put(2) })
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}

fun genericAndMember(): Int {
    val result = bodyBuild {
        send(1)
        put(identity(get()))
    }
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}

fun callableReference(): Int {
    val result = bodyBuild {
        put(1)
        val consumer: (Int) -> Unit = this::put
        consumer(2)
    }
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}

fun delegate(): Int {
    val result = bodyBuild {
        put(1)
        val delegated by lazy { get() }
        put(delegated)
    }
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}

fun branchLoopTry(flag: Boolean): Int {
    val result = bodyBuild {
        val local = if (flag) 1 else 2
        var value = local
        value = 3
        put(value)
        for (i in 0..1) {
            put(local)
        }
        try {
            put(4)
        } catch (_: Exception) {
            put(5)
        }
    }
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}

fun explicitReturn(): Int {
    val result = bodyReturn {
        put(1)
        return@bodyReturn get()
    }
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}
