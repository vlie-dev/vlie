//! verdict: kotlinc 2.4.20 reject h=179db73971a9faa4 RECURSIVE_TYPEALIAS_EXPANSION@6:23 RECURSIVE_TYPEALIAS_EXPANSION@7:24
typealias First = Int
typealias Second = Int

class CyclicMembers {
    typealias First = Second //~ K06001
    typealias Second = First //~ K06001

    fun local() {
        class First
        val value: First? = null
    }
}

class ForwardMembers {
    typealias First = Second
    typealias Second = String
    typealias Callback = (First) -> Unit

    val value: First = "text"
    val callback: Callback? = null
}
