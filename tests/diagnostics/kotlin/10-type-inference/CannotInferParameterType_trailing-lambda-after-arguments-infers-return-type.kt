//! verdict: kotlinc 2.4.20 accept h=c98dbacf6ee5dcce
//! tests: K10006 trailing-lambda-after-arguments-infers-return-type
//! expect: none
// A trailing lambda after a generic call's parenthesized arguments is the
// call's last argument: a type parameter fixed by those arguments (whether
// positional, named, reordered, defaulted, or vararg) types the lambda's
// receiver or parameter, and a type parameter that only the lambda's body
// determines is inferred from that body across bare, member, extension, and
// constructor calls.
fun <T, R> withReceiver(receiver: T, block: T.() -> R): R = receiver.block()

fun <T, R> withParameter(receiver: T, block: (T) -> R): R = block(receiver)

fun withIntReceiver(receiver: Int, block: Int.() -> Int): Int = receiver.block()

fun <T, R> withDefault(receiver: T, tag: String = "", block: T.() -> R): R = receiver.block()

fun <T, R> withLeadingDefault(tag: String = "", receiver: T, block: T.() -> R): R =
    receiver.block()

fun <T, R> withReordered(receiver: T, count: Int, block: T.() -> R): R = receiver.block()

fun <T, R> withVararg(vararg items: T, block: T.() -> R): R = items[0].block()

class Builder<T> {
    private var last: T? = null
    fun add(value: T) {
        last = value
    }
    fun getOr(fallback: T): T = last ?: fallback
}

fun <T> buildWithDefault(tag: String = "", block: Builder<T>.() -> Unit): Builder<T> {
    val b = Builder<T>()
    b.block()
    return b
}

class Holder<T>(val value: T) {
    fun <R> map(seed: Int, block: (T) -> R): R = block(value)
    fun <R> mapWithReceiver(seed: Int, block: T.() -> R): R = value.block()
    fun <R> withLeadingDefault(tag: String = "", seed: Int, block: T.() -> R): R = value.block()
    fun <R> withReordered(seed: Int, tag: String, block: T.() -> R): R = value.block()
    fun <R> withVararg(vararg seeds: Int, block: T.() -> R): R = value.block()
    fun <U> buildWithDefault(tag: String = "", block: Builder<U>.() -> Unit): Builder<U> {
        val b = Builder<U>()
        b.block()
        return b
    }
    fun selfMap(): Int = mapWithReceiver(0) { value.toString().length }
}

fun <T, R> Holder<T>.extLeadingDefault(tag: String = "", seed: Int, block: T.() -> R): R =
    value.block()

fun <T, R> Holder<T>.extReordered(seed: Int, tag: String, block: (T) -> R): R =
    block(value)

fun <T, R> Holder<T>.extVararg(vararg seeds: Int, block: T.() -> R): R =
    value.block()

class Runner(tag: String = "", val seed: Int, block: String.() -> Int) {
    val result: Int = "text".block()
}

class ReorderedRunner(val seed: Int, val tag: String, block: (String) -> Int) {
    val result: Int = block(tag)
}

class TaggedRunner<T>(tag: String = "", val value: T, block: T.() -> Int) {
    val result: Int = value.block()
}

class VarargRunner(vararg seeds: Int, block: String.() -> Int) {
    val result: Int = "text".block() + seeds.size
}

fun use(holder: Holder<String>?, items: Array<String>): Int {
    val a: Int = withReceiver(1) { this }
    val b: Int = withParameter(1) { it }
    val c: Int = withIntReceiver(1) { this }
    val d: Int = withReceiver("text") { length }
    val e: Int = withParameter("text") { it.length }
    val f: String = withReceiver(1) { toString() }
    val g = withParameter(1) { it + 1 }
    val h: Int = Holder("text").map(0) { it.length }
    val i: Int = Holder("text").mapWithReceiver(0) { length }
    val j = withReceiver(Holder(2)) { value * 2 }
    val k = withReceiver(1) { this }
    val l = withParameter(1) { it }
    val m = withReceiver("text") { length }
    val n = Holder("text").mapWithReceiver(0) { length }
    val o = withDefault("text") { length }
    val p = withLeadingDefault(receiver = "text") { length }
    val q = withReordered(count = 1, receiver = "text") { length }
    val r = withVararg("a", "b") { length }
    val s = withVararg(*items) { length }
    val t = withVararg(items = items) { length }
    val u = buildWithDefault { add("hi") }.getOr("").length
    val v = holder?.mapWithReceiver(0) { length } ?: 0
    val w = Holder("text").withLeadingDefault(seed = 1) { length }
    val x = Holder("text").withReordered(tag = "x", seed = 1) { length }
    val y = Holder("text").withVararg(1, 2) { length }
    val z = Holder("text").buildWithDefault { add("hi") }.getOr("").length
    val ext1 = Holder("text").extLeadingDefault(seed = 1) { length }
    val ext2 = Holder("text").extReordered(tag = "x", seed = 1) { it.length }
    val ext3 = Holder("text").extVararg(1, 2) { length }
    val ctor1 = Runner(seed = 1) { length }.result
    val ctor2 = ReorderedRunner(tag = "text", seed = 1) { it.length }.result
    val ctor3 = TaggedRunner<String>(value = "text") { length }.result
    val ctor4 = VarargRunner(1, 2) { length }.result
    val typed: Int =
        k + l + m + n + o + p + q + r + s + t + u + v + w + x + y + z +
            ext1 + ext2 + ext3 + ctor1 + ctor2 + ctor3 + ctor4
    return a + b + c + d + e + f.length + g + h + i + j + typed
}
