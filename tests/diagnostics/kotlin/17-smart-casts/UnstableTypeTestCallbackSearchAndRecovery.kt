//! verdict: kotlinc 2.5.0 reject h=624b41056827166f SMARTCAST_IMPOSSIBLE@11:32 ARGUMENT_TYPE_MISMATCH@14:43
class Holder(var value: Any)

fun <T> useText(x: String, f: (String) -> T): T = f(x)

fun recoverTarget(a: Int, b: Int): Int = a + b
fun recoverTarget(a: Int): String = a.toString()

fun testUnstableTypeTestCallbackAndRecovery(h: Holder) {
    if (h.value is String) {
        val len: Int = useText(h.value) { it.length } //~ K17001
        val keep: Int = len
    }
    val recovered: String = recoverTarget("bad") //~ K11003
}
