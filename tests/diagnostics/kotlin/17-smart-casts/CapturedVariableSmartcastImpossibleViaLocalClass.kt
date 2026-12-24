class Box {
    val size: Int = 0
}

fun inMethod(p: Box?): Int {
    var x = p
    if (x != null) {
        class Reset {
            fun run() {
                x = null
            }
        }
        Reset().run()
        return x.size
            // ^ K17005 local-class-member-write
    }
    return 0
}

fun inInitBlock(p: Box?): Int {
    var x = p
    if (x != null) {
        class Reset {
            init {
                x = null
            }
        }
        println(Reset())
        return x.size
            // ^ K17005 local-class-member-write
    }
    return 0
}

fun inConstructor(p: Box?): Int {
    var x = p
    if (x != null) {
        class Reset {
            constructor() {
                x = null
            }
        }
        println(Reset())
        return x.size
            // ^ K17005 local-class-member-write
    }
    return 0
}

fun inPropertyInitializer(p: Box?, clear: Boolean): Int {
    var x = p
    if (x != null) {
        class Reset {
            val done: Boolean = if (clear) {
                x = null
                true
            } else {
                false
            }
        }
        println(Reset().done)
        return x.size
            // ^ K17005 local-class-member-write
    }
    return 0
}

fun inAccessor(p: Box?): Int {
    var x = p
    if (x != null) {
        class Reset {
            val done: Boolean
                get() {
                    x = null
                    return true
                }
        }
        println(Reset().done)
        return x.size
            // ^ K17005 local-class-member-write
    }
    return 0
}
