class Box {
    fun size() = 1
}

fun interface Sizer {
    fun of(box: Box): Int
}

class Pick {
    operator fun get(by: (Box) -> Int) = 1
}

fun sized(sizer: Sizer) {}

fun take(f: (Box) -> Int) {}

fun use(f: (((Box) -> Int) -> Unit) -> Unit) {}

fun targets() {
    val expected: (Box) -> Int = { it.size() }
    val extended: Box.(Int) -> Unit = { it.plus(size()) }
    val none: () -> Int = { 2 }
    val constructed = Sizer { it.size() }
}

fun calls(boxes: List<Box>, tasks: List<() -> Int>, handlers: MutableList<(Box) -> Int>, pick: Pick) {
    boxes.map { it.size() }
    sized { it.size() }
    java.util.Optional.of(Box()).map { it.size() }
    tasks.map { it() }
    handlers += { it.size() }
    pick[{ it.size() }]
    use { it { it.size() } }
}

fun nested(boxes: List<Box>, any: List<Any>) {
    boxes.forEach { listOf("").map { s -> it.size() } }
    boxes.forEach { Thread { it.size() } }
    any.forEach { if (it is Box) listOf("").map { s -> it.size() } }
}

fun untargeted(boxes: List<Box>) {
    boxes.forEach { val thunk = { it.size() }; thunk() }
    boxes.forEach { val wide: Any = { it.size() } }
    boxes.forEach { take { -> it.size() } }
}

fun hidden(it: String) {
    take { it.size() }
    listOf(1).forEach { val it = ""; it.length }
}
