//! language-version: 2.0
//! varies: the declared version, which below 2.0 is read as 2.0
sealed interface Shape
class Circle : Shape
@JvmInline value class Id(val raw: Int)
fun interface Callback { fun run() }
data object Singleton
fun <T> keep(x: T & Any): T & Any = x
fun sum(a: Int, b: Int,): Int = a + b
val numbers = 0..<10
interface Api {
    companion object {
        @JvmStatic fun create(): Int = 1
        @JvmField val LIMIT = 10
    }
}
enum class Color { RED, }
val colors = Color.entries
const val HALF = (-7).floorDiv(2)
fun describe(x: Any) = when (x) {
    is String if x.length > 0 -> 1 //~ K27005 when-guard-without-opt-in
    else -> 0
}
class Box {
    typealias Name = String //~ K27009 nested-type-alias-without-opt-in
}
