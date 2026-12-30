//! tests: K16015 pcla-non-resolvable-delegate
//! verdict: kotlinc 2.5.0 reject h=20a3fa76a8d491c2 DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH@10:31 DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH@16:27
import kotlin.reflect.KProperty
interface Source<T> {
    fun put(value: T)
    operator fun getValue(ref: Any?, property: KProperty<*>): T
}
fun <T> build(block: Source<T>.() -> Unit): T = TODO()
fun test() {
    build { val value: String by this } //~ K16015
}

fun laterFixed() {
    build {
        put("text")
        val value: String by this //~ K16015
    }
}
