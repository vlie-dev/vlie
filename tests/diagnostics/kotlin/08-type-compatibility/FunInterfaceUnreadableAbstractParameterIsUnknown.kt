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
