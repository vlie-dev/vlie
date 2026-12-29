//! verdict: kotlinc 2.4.20 accept h=f6da1faad0c0a571
//! tests: K06009 bare-companion-value
//! expect: none
class Plain {
    companion object {
        fun make(): Int = 1
    }
}

class Named {
    companion object Factory {
        val size: Int = 2
    }
}

interface WithCompanion {
    companion object
}

enum class Level {
    LOW;

    companion object
}

fun take(a: Any) {}

fun f(): Int {
    val p = Plain
    val n = Named
    val i = WithCompanion
    val l = Level
    take(Plain)
    return Plain.make() + Named.size + p.make() + n.size
}
