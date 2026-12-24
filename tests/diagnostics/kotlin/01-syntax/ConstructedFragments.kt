//! expect: none
//! verdict: kotlinc 2.4.20 accept h=6f07a4aca552f53b
typealias Render = suspend String?.(Int) -> String
interface Renderer { fun render(count: Int): String }
fun render(value: String?, n: Int = 0): String {
    val (count, _) = Pair(n, false)
    return when (count) { 0 -> "empty"; else -> run result@ { return@result "\$\"\\ ${value?.length ?: count}" } }
}
