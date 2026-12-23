//! verdict: kotlinc 2.4.20 reject h=5387f83bd4dae00a UNSAFE_CALL@6:10 UNRESOLVED_REFERENCE@7:10 UNRESOLVED_REFERENCE@8:5
class Node { var next: Node? = null; var value: Int = 0 }
fun use(node: Node, other: Node?, map: MutableMap<String, Int>, array: IntArray) {
    node.value = 1
    other?.value = 2
    other.value = 3 //~ K12004 nullable-receiver
    node.absent = 1 //~ K06004 unknown-property
    missing.value = 1 //~ K06004 unknown-receiver
    map["x"] = 1
    array[0] = 2
    node.next = null
}
