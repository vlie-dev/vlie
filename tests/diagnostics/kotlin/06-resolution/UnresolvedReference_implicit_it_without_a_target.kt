//! verdict: kotlinc 2.4.20 reject h=a6aef4b1281cd4be UNRESOLVED_REFERENCE@11:16 UNRESOLVED_REFERENCE@12:24 UNRESOLVED_REFERENCE@14:20 UNRESOLVED_REFERENCE@17:14 INITIALIZER_TYPE_MISMATCH@21:18 UNRESOLVED_REFERENCE@21:22 UNRESOLVED_REFERENCE@25:37 UNRESOLVED_REFERENCE@26:20 UNRESOLVED_REFERENCE@29:11 UNRESOLVED_REFERENCE@34:19 UNRESOLVED_REFERENCE@35:23 UNRESOLVED_REFERENCE@36:33 UNRESOLVED_REFERENCE@37:18 UNRESOLVED_REFERENCE@38:39 UNRESOLVED_REFERENCE@39:28 UNRESOLVED_REFERENCE@43:11 CANNOT_INFER_PARAMETER_TYPE@44:5 UNRESOLVED_REFERENCE@44:14 UNRESOLVED_REFERENCE@45:18 CANNOT_INFER_PARAMETER_TYPE@46:5 UNRESOLVED_REFERENCE@46:13 CANNOT_INFER_PARAMETER_TYPE@47:5 CANNOT_INFER_PARAMETER_TYPE@47:10 UNRESOLVED_REFERENCE@47:14 CANNOT_INFER_PARAMETER_TYPE@48:11 CANNOT_INFER_PARAMETER_TYPE@48:15 UNRESOLVED_REFERENCE@48:26 CANNOT_INFER_PARAMETER_TYPE@49:11 CANNOT_INFER_PARAMETER_TYPE@49:15 CANNOT_INFER_PARAMETER_TYPE@49:28 UNRESOLVED_REFERENCE@49:33 UNRESOLVED_REFERENCE@54:37 UNRESOLVED_REFERENCE@55:30 CANNOT_INFER_PARAMETER_TYPE@56:32 UNRESOLVED_REFERENCE@56:42 UNRESOLVED_REFERENCE@56:55 UNRESOLVED_REFERENCE@57:33 CANNOT_INFER_PARAMETER_TYPE@58:11 CANNOT_INFER_PARAMETER_TYPE@58:15 CANNOT_INFER_PARAMETER_TYPE@58:20 UNRESOLVED_REFERENCE@58:28
//! tests: K06004 implicit-it-without-a-target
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
