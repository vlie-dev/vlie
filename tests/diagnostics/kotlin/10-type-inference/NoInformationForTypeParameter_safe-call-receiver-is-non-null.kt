//! tests: K10003 safe-call-receiver-is-non-null
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f53883c14ada8daf
// A safe call runs on a value, so its receiver's type holds no null.
fun f(s: String) = s
fun <T, R> T.apply1(block: (T) -> R): R = block(this)
fun safe(s: String?, m: Map<String, String>, l: List<String?>) {
    s?.let { f(it) }
    s?.let { x -> f(x) }
    s?.also { f(it) }?.length
    s?.run { f(this) }
    s?.apply { f(this) }
    s?.apply1 { f(it) }
    m["a"]?.let { f(it) }
    l.firstOrNull()?.let { f(it) }
}
