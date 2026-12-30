//! tests: K10008 pcla-unfixed-explicit-receiver
//! tests: K10008 pcla-recovery
//! tests: K10008 pcla-binary-member
//! verdict: kotlinc 2.5.0 reject h=15291cb8bdc7d764 BUILDER_INFERENCE_STUB_RECEIVER@13:9 BUILDER_INFERENCE_STUB_RECEIVER@18:9 BUILDER_INFERENCE_STUB_RECEIVER@22:31 BUILDER_INFERENCE_STUB_RECEIVER@30:9 BUILDER_INFERENCE_STUB_RECEIVER@34:9 BUILDER_INFERENCE_STUB_RECEIVER@43:9 BUILDER_INFERENCE_STUB_RECEIVER@47:9 BUILDER_INFERENCE_STUB_RECEIVER@52:9 BUILDER_INFERENCE_STUB_RECEIVER@62:9 BUILDER_INFERENCE_STUB_RECEIVER@67:9 BUILDER_INFERENCE_STUB_RECEIVER@72:11
interface Sink<T> {
    fun get(): T
    fun put(value: T)
}
fun <T> build(block: Sink<T>.() -> Unit): T = TODO()
fun <T> T.mark() {}
fun test() {
    build {
        get().mark() //~ K10008
        put("text")
        get().length
    }
    build {
        get().toString() //~ K10008
        put("text")
    }
    build {
        val ref: () -> Unit = get()::mark //~ K10008
        put("text")
    }
}
val <T> T.flag: Boolean get() = true
operator fun <T> T.plus(value: Int): Unit = Unit
fun propertiesAndOperators() {
    build {
        get().flag //~ K10008
        put("text")
    }
    build {
        get() + 1 //~ K10008
        put("text")
    }
}
operator fun <T> T.compareTo(value: Int): Int = 0
operator fun <T> T.set(index: Int, value: Int) {}
operator fun <T> T.plusAssign(value: Int) {}
fun moreOperators() {
    build {
        get() < 1 //~ K10008
        put("text")
    }
    build {
        get()[0] = 1 //~ K10008
        put("text")
    }
    build {
        val value = get()
        value += 1 //~ K10008
        put("text")
    }
}

operator fun <T> T.iterator(): Iterator<Int> = emptyList<Int>().iterator()
operator fun <T> T.inc(): T = this
operator fun <T> T.dec(): T = this
fun writtenIteratorAndUpdates() {
    build {
        get().iterator() //~ K10008
        put("text")
    }
    build {
        var value = get()
        value++ //~ K10008
        put("text")
    }
    build {
        var value = get()
        --value //~ K10008
        put("text")
    }
}
