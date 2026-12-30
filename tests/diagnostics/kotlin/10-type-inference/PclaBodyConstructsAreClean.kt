//! verdict: kotlinc 2.5.0 accept h=2ad8fc5258488269
//! expect: none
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
            put("text")
        })
    }
    return result.length
}

fun several(): Int {
    val result = bodyPair({ put("first") }, { put("second") })
    return result.length
}

fun genericAndMember(): Int {
    val result = bodyBuild {
        send("text")
        put(identity(get()))
    }
    return result.length
}

fun callableReference(): Int {
    val result = bodyBuild {
        put("text")
        val consumer: (String) -> Unit = this::put
        consumer("more")
    }
    return result.length
}

fun delegate(): Int {
    val result = bodyBuild {
        put("text")
        val delegated by lazy { get() }
        put(delegated)
    }
    return result.length
}

fun branchLoopTry(flag: Boolean): Int {
    val result = bodyBuild {
        val local = if (flag) "a" else "b"
        var value = local
        value = "c"
        put(value)
        for (i in 0..1) {
            put(local)
        }
        try {
            put("d")
        } catch (_: Exception) {
            put("e")
        }
    }
    return result.length
}

fun explicitReturn(): Int {
    val result = bodyReturn {
        put("text")
        return@bodyReturn get()
    }
    return result.length
}
