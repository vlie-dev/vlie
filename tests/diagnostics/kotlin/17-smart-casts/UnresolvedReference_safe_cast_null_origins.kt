//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b94d82b6a9c1d933
//! tests: K06004 safe-cast-null-origins
interface Origin { val id: Int }
interface Detail { val node: Node?; val number: Int }
class Node(val marker: String?)

fun direct(value: Origin?): Int {
    if ((value as? Detail) == null) return 0
    return value.id + value.number
}

fun chained(value: Origin?): Int {
    if ((value as? Detail)?.node?.marker == null) return 0
    return value.id + value.number
}

fun elvis(value: Origin?): Int {
    (value as? Detail)?.node?.marker ?: return 0
    return value.id + value.number
}

class Holder(val item: Origin?)

fun stableProperty(box: Holder): Int {
    if ((box.item as? Detail)?.node == null) return 0
    return box.item.id + box.item.number
}
