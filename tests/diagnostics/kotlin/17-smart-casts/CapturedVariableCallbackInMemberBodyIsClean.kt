//! tests: K17005 value-stored-in-member-body
//! expect: none
class Box {
    val size: Int = 0
}

interface Sink {
    fun put(b: Box)
}

// A member body that stores a value of the narrowed type keeps the smart
// cast, as the callback idiom relies on. Only a stored `null` counts.
fun anonymousCallback(): Int {
    var found: Box? = null
    val sink = object : Sink {
        override fun put(b: Box) {
            found = b
        }
    }
    sink.put(Box())
    return if (found != null) found.size else 0
}

fun localClassCallback(): Int {
    var found: Box? = null
    class Collect : Sink {
        override fun put(b: Box) {
            found = b
        }
    }
    Collect().put(Box())
    return if (found != null) found.size else 0
}

fun compoundAssignment(p: String?): Int {
    var s = p
    if (s != null) {
        val append = object : Runnable {
            override fun run() {
                s += "!"
            }
        }
        append.run()
        return s.length
    }
    return 0
}

fun increment(p: Int?): Int {
    var n = p
    if (n != null) {
        val bump = object : Runnable {
            override fun run() {
                n++
            }
        }
        bump.run()
        return n + 1
    }
    return 0
}
