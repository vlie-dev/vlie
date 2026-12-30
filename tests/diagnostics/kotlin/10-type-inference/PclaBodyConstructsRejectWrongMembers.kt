//! verdict: kotlinc 2.5.0 reject h=4197b5757f9b0185 UNRESOLVED_REFERENCE@23:19 UNRESOLVED_REFERENCE@29:19 UNRESOLVED_REFERENCE@38:19 UNRESOLVED_REFERENCE@47:19 UNRESOLVED_REFERENCE@55:19 UNRESOLVED_REFERENCE@74:19 UNRESOLVED_REFERENCE@82:19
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
        val consumer: (Int) -> Unit = this::put
        consumer(2)
    }
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}

fun delegate(): Int {
    val result = bodyBuild {
        val delegated: Int by lazy { get() }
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
        return@bodyReturn 1
    }
    return result.length
    //     ^^^^^^^^^^^^^ K06004
}
