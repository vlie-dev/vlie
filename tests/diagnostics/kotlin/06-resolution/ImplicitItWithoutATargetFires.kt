class Box {
    fun size() = 1
}

fun <T> same(value: T): T = value

fun any(value: Any) {}

val stored = { it } //~ K06004
val readable get() = { it } //~ K06004

fun returned() = { it } //~ K06004

fun returnedAsAny(): Any {
    return { it } //~ K06004
}

fun <T> generic(): T {
    val value: T = { it } //~ K06004
    return value
}

class Holder(val byDefault: Any = { it }) { //~ K06004
    val member = { it } //~ K06004

    init {
        { it }.hashCode() //~ K06004
    }
}

fun locals(flag: Boolean, other: Any) {
    val local = { it } //~ K06004
    val wide: Any = { it } //~ K06004
    val base: Function<Int> = { it.hashCode() } //~ K06004
    val cast = { it.hashCode() } as (Box) -> Int //~ K06004
    val branch = if (flag) 1 else { { it } } //~ K06004
    val equal = other == { it } //~ K06004
}

fun arguments(boxes: List<Box>) {
    any { it } //~ K06004
    listOf({ it }) //~ K06004
    val pair = { it } to 1 //~ K06004
    run { { it } } //~ K06004
    lazy { { it } } //~ K06004
    boxes.map { box -> { it } } //~ K06004
    boxes.map { box -> box to { it } } //~ K06004
}

fun nested(boxes: List<Box>) {
    // The outer parameter has its type here, so its missing member reports.
    boxes.forEach { val task = { it.missing() }; task() } //~ K06004
    boxes.forEach { any { it.missing() } } //~ K06004
    boxes.forEach { val task = same { it.missing() }; task() } //~ K06004
    boxes.forEach { listOf({ it.missing() }, { 1 }) } //~ K06004
    boxes.map { it to { it.missing() } } //~ K06004
}
