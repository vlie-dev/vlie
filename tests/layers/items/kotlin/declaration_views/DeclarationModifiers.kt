expect typealias Id = String
fun interface Action { fun run() }
value class Meters(val v: Double)
interface Box<in I, out O>
inline fun <reified T : Any> cast(x: Any): T = x as T
suspend fun pause() {}

fun <T : Any, U> constrained(t: T, u: U)
    where T : CharSequence, U : Any, T : Comparable<T> {}

fun <T, T> recovered() where T : Any {}
