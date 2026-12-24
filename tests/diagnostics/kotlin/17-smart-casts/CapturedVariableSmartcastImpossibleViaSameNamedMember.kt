class Box {
    val size: Int = 0
}

open class Holder {
    var x: Box? = null
}

// An unqualified name in a member body resolves to the enclosing local
// before a member of the same name, so the write reassigns the local.
fun declaredMember(p: Box?): Int {
    var x = p
    if (x != null) {
        val reset = object : Runnable {
            var x: Box? = null

            override fun run() {
                x = null
            }
        }
        reset.run()
        return x.size
            // ^ K17005 same-named-member-write
    }
    return 0
}

fun inheritedMember(p: Box?): Int {
    var x = p
    if (x != null) {
        val reset = object : Holder() {
            fun run() {
                x = null
            }
        }
        reset.run()
        return x.size
            // ^ K17005 same-named-member-write
    }
    return 0
}
