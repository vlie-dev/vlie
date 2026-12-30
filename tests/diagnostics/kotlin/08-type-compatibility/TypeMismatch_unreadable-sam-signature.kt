//! verdict: kotlinc 2.4.20 reject h=7c9a7207114c669d UNRESOLVED_REFERENCE@8:16 FUN_INTERFACE_WRONG_COUNT_OF_ABSTRACT_MEMBERS@16:1 UNRESOLVED_REFERENCE@17:16 INITIALIZER_TYPE_MISMATCH@24:29
//! tests: K08001 unreadable-sam-signature
fun interface Known {
    fun run(s: String)
}

fun interface Broken {
    fun run(m: Missing)
    //~^ K06001
}

interface Base {
    fun run(s: String)
}

fun interface BrokenOverride : Base {
    fun run(m: Missing)
    //~^ K06001
}

fun use() {
    val ok: Known = { _: String -> }
    val broken: Broken = { _: Any -> }
    val sub: BrokenOverride = { _: Any -> }
}
