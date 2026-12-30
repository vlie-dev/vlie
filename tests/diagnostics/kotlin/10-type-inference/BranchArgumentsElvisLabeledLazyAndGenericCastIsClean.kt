//! expect: none
//! verdict: kotlinc 2.5.0 accept h=6770a801544c957f RETURN_VALUE_NOT_USED@32:16 RETURN_VALUE_NOT_USED_COERCION@33:14 RETURN_VALUE_NOT_USED_COERCION@50:77
// ===== file: JavaTxn.java =====
public interface JavaTxn {
    <T> T get(int index);
}
// ===== file: Use.kt =====
class Box<T>
fun <T> box(): Box<T> = Box()
class E
class Ext<K>
fun E.take(k: Box<String>) {}
fun <K> Ext<K>.put(k: K) {}
operator fun <K> Ext<K>.invoke(k: K) {}

fun plainBranch(e: E, c: Boolean) = e.take(if (c) box() else box())
fun elvisBranch(e: E, k: Box<String>?) = e.take(k ?: box())
fun genericBranch(e: Ext<Box<String>>, c: Boolean) = e.put(if (c) box() else box())
fun invokedBranch(e: Ext<Box<String>>, c: Boolean) = e(if (c) box() else box())

class SessionCtx {
    fun <T> consumeSessionAttribute(key: String): T? = null
    fun result(str: String) {}
    fun result(bytes: ByteArray) {}
}
fun elvisOverload(ctx: SessionCtx) =
    ctx.result(ctx.consumeSessionAttribute("attr") ?: "Consumed")

val show: (Int, String) -> Unit by lazy {
    val n = 1
    return@lazy { number, text ->
        number + n
        text.length
    }
}

class ListDelegate<T>(private val fn: () -> List<T>) {
    operator fun getValue(thisRef: Any?, property: kotlin.reflect.KProperty<*>): List<T> = fn()
}
object DelegateHolder {
    fun <T> listOfLazy(fn: () -> List<T>): ListDelegate<T> = ListDelegate(fn)
}
val qualifiedCompositeDelegate: List<String> by DelegateHolder.listOfLazy { emptyList() }

fun <T> applyBranchLambda(c: Boolean, f: () -> List<T>, sink: (T) -> Unit) {
    val xs = f()
    if (xs.isNotEmpty()) sink(xs[0])
}
fun branchInsideLambda(c: Boolean) {
    applyBranchLambda(c, { if (c) emptyList() else listOf("ok") }, { s -> s.length })
}

fun castGenericJavaResult(transaction: JavaTxn): String =
    transaction.get(0) as String
