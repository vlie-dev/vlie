//! verdict: kotlinc 2.5.0 accept h=dfcd8368a8bbb22e RETURN_VALUE_NOT_USED_COERCION@23:56 RETURN_VALUE_NOT_USED_COERCION@32:48 RETURN_VALUE_NOT_USED@36:24 RETURN_VALUE_NOT_USED@37:26 RETURN_VALUE_NOT_USED_COERCION@42:50 RETURN_VALUE_NOT_USED_COERCION@47:35
//! tests: K06004 implicit-it-of-the-innermost-lambda
//! expect: none
class Box {
    fun size() = 1
}

fun interface Sizer {
    fun of(box: Box): Int
}

fun sized(sizer: Sizer) {}

fun later(task: () -> Unit) {}

val typed: (Box) -> Int = { it.size() }
val extended: Box.(Int) -> Int = { it.plus(size()) }
val made = Sizer { it.size() }

fun outerIt(boxes: List<Box>) {
    // A lambda that names its parameters or takes none leaves `it` to the
    // lambda around it.
    boxes.forEach { listOf(1).forEach { n -> it.size() + n } }
    boxes.forEach { later { -> it.size() } }
    boxes.forEach { later { it.size() } }
    boxes.forEach { Thread { it.size() }.start() }
    boxes.forEach { sized { listOf(it).size + it.size() } }
}

fun narrowed(values: List<Any?>) {
    values.forEach { if (it is Box) later { it.size() } }
    values.forEach { if (it != null) listOf(1).map { n -> it.hashCode() + n } }
}

fun called(tasks: List<() -> Int>, scales: List<(Int) -> Int>) {
    tasks.map { it() }.map { it.plus(1) }
    scales.map { it(2) }.map { it.plus(1) }
}

fun hiddenNames(it: String): Int {
    sized { it.size() }
    listOf(Box()).forEach { val it = "local"; it.length }
    return it.length
}

class Holder(val it: String) {
    fun ofProperty() = later { it.length }
}
