//! tests: K08001 java-optional-result
//! verdict: kotlinc 2.4.20 reject h=3fe81c92ee1ca54d INITIALIZER_TYPE_MISMATCH@15:20
import java.util.Optional
fun nullable(): String? = null
fun take(o: Optional<String>) {}
class Holder {
    private val value = Optional.ofNullable(nullable())
    fun use() { take(value) }
}
fun <T> generic(t: T): Optional<T & Any> = Optional.ofNullable(t)
fun use(o: Optional<String>) {
    take(Optional.ofNullable(nullable()))
    take(Optional.empty())
    val value: String = o.get()
    val wrong: Int = Optional.ofNullable(nullable()).get() //~ K08001
}
