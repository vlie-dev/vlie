class Box {
    val size: Int = 0
}

fun inInitBlock(p: Box?): Int {
    var x = p
    if (x != null) {
        val holder = object {
            init {
                val reset = { x = null }
                reset()
            }
        }
        println(holder)
        return x.size
            // ^ K17005 closure-in-anonymous-object-write
    }
    return 0
}

fun inPropertyInitializer(p: Box?): Int {
    var x = p
    if (x != null) {
        val holder = object {
            val reset: () -> Unit = { x = null }
        }
        holder.reset()
        return x.size
            // ^ K17005 closure-in-anonymous-object-write
    }
    return 0
}

fun inAccessor(p: Box?): Int {
    var x = p
    if (x != null) {
        val holder = object {
            val count: Int
                get() {
                    fun reset() {
                        x = null
                    }
                    reset()
                    return 1
                }
        }
        println(holder.count)
        return x.size
            // ^ K17005 closure-in-anonymous-object-write
    }
    return 0
}

fun createdInClosure(p: Box?): Int {
    var x = p
    if (x != null) {
        val make = {
            object {
                init {
                    x = null
                }
            }
        }
        println(make())
        return x.size
            // ^ K17005 anonymous-object-in-closure-write
    }
    return 0
}
