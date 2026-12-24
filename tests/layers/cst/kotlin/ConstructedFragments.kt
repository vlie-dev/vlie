typealias Render = suspend String?.(Int) -> String
interface Renderer { fun render(count: Int): String }
fun render(value: String?, n: Int = 0): String {
    val (count, _) = Pair(n, false)
    return when (count) { 0 -> "empty"; else -> run result@ { return@result "\$\"\\ ${value?.length ?: count}" } }
}
fun (suspend () -> Int)?.invokeOrZero() = 0

fun cast(value: Any) = when (value) {
    else -> { value as () -> Int }
}
