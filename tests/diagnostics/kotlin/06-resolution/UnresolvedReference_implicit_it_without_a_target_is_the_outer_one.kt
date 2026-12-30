//! verdict: kotlinc 2.5.0 accept h=1dae0253540388df RETURN_VALUE_NOT_USED_COERCION@21:47 RETURN_VALUE_NOT_USED_COERCION@22:57 RETURN_VALUE_NOT_USED_COERCION@24:52 RETURN_VALUE_NOT_USED_COERCION@25:60 RETURN_VALUE_NOT_USED_COERCION@26:76 RETURN_VALUE_NOT_USED_COERCION@27:56 RETURN_VALUE_NOT_USED_COERCION@28:35 RETURN_VALUE_NOT_USED@29:51 RETURN_VALUE_NOT_USED@30:56
//! tests: K06004 implicit-it-without-a-target-is-the-outer-one
//! expect: none
class Box {
    fun size() = 1
}

fun <T> same(value: T): T = value

fun <T> both(first: T, second: T): T = first

fun <T> applied(value: T, use: (T) -> Int) {}

fun <R> chained(make: () -> R, use: (R) -> Unit) {}

fun any(value: Any) {}

val known: (Box) -> Int = { 1 }

fun outerIt(boxes: List<Box>, flag: Boolean, maybe: (() -> Int)?) {
    boxes.forEach { val task = { it.size() }; task() }
    boxes.forEach { val task: Any = { it.size() }; task.hashCode() }
    boxes.forEach { any { it.size() } }
    boxes.forEach { val task = same { it.size() }; task() }
    boxes.forEach { val task = both({ it.size() }, { 1 }); task() }
    boxes.forEach { val task = if (flag) { { it.size() } } else { { 2 } }; task() }
    boxes.forEach { val task = maybe ?: { it.size() }; task() }
    boxes.forEach { { it.size() }.invoke() }
    boxes.map { run { { it.size() } } }.first()().plus(1)
    boxes.map { it to { it.size() } }.first().second().plus(1)
}

// Another part of the expression gives these lambdas a target.
fun informed(flag: Boolean, maybe: ((Box) -> Int)?) {
    val branch = if (flag) known else { { it.size() } }
    val entry = when { flag -> known else -> { { it.size() } } }
    val tried = try { known } catch (e: Exception) { { it.size() } }
    val fallback = maybe ?: { it.size() }
    both({ it.size() }, { box: Box -> box.size() })
    applied({ it.size() }, { size: (Box) -> Int -> 1 })
    chained({ { it.size() } }, { size: (Box) -> Int -> })
    val returned = run {
        if (flag) return@run known
        { it.size() }
    }
    val list: List<(Box) -> Int> = listOf({ it.size() })
    val array: Array<(Box) -> Int> = arrayOf({ it.size() })
    val pair: Pair<(Box) -> Int, Int> = Pair({ it.size() }, 1)
}
