//! tests: K17005 anonymous-object-in-place-write
//! expect: none
class Box {
    val size: Int = 0
}

// An anonymous object's `init` blocks, property initializers and accessors
// capture no local they write directly: kotlinc runs the first two in place
// where the object is created and records no capture for an accessor.
fun inInitBlock(p: Box?): Int {
    var x = p
    val holder = object {
        init {
            x = p
        }
    }
    if (x != null) {
        return x.size
    }
    println(holder)
    return 0
}

fun inPropertyInitializer(p: Box?, reset: Boolean): Int {
    var x = p
    val holder = object {
        val count = if (reset) {
            x = null
            0
        } else {
            1
        }
    }
    if (x != null) {
        return x.size
    }
    return holder.count
}

fun inGetter(p: Box?): Int {
    var x = p
    if (x != null) {
        val holder = object {
            val count: Int
                get() {
                    x = null
                    return 1
                }
        }
        println(holder.count)
        return x.size
    }
    return 0
}

fun inSetter(p: Box?): Int {
    var x = p
    if (x != null) {
        val holder = object {
            var count: Int = 0
                set(value) {
                    x = null
                    field = value
                }
        }
        holder.count = 1
        return x.size
    }
    return 0
}
