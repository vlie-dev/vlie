//! verdict: kotlinc 2.4.20 reject h=d07158802067cf8b UNRESOLVED_REFERENCE@9:20 UNRESOLVED_REFERENCE@15:25 SMARTCAST_IMPOSSIBLE@22:12 SMARTCAST_IMPOSSIBLE@28:12
interface Origin
interface Detail { val label: String?; val number: Int; fun count(): Int }
class Holder(val item: Origin)

fun selectorWrite(value: Origin, other: Origin): Int {
    var current = value
    if ((current as? Detail)?.let { current = other; it.number } == null) return 0
    return current.number //~ K06004
}

fun laterOperandWrite(value: Holder, other: Holder): Int {
    var current = value
    if ((current.item as? Detail)?.label == null || run { current = other; false }) return 0
    return current.item.number //~ K06004
}

class MutableHolder(var item: Origin)

fun unstableProperty(box: MutableHolder): Int {
    if ((box.item as? Detail)?.label == null) return 0
    return box.item.number
//         ^ K17001 qualified-leaf
}

fun unstableMethod(box: MutableHolder): Int {
    if ((box.item as? Detail)?.label == null) return 0
    return box.item.count()
//         ^ K17001 qualified-leaf
}
