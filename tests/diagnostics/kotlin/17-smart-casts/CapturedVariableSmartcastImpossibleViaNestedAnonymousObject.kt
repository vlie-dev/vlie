class Box {
    val size: Int = 0
}

fun inMethod(p: Box?): Int {
    var x = p
    if (x != null) {
        val outer = object : Runnable {
            override fun run() {
                val inner = object : Runnable {
                    override fun run() {
                        x = null
                    }
                }
                inner.run()
            }
        }
        outer.run()
        return x.size
            // ^ K17005 nested-anonymous-object-write
    }
    return 0
}

fun inInitBlock(p: Box?): Int {
    var x = p
    if (x != null) {
        val outer = object {
            init {
                val inner = object : Runnable {
                    override fun run() {
                        x = null
                    }
                }
                inner.run()
            }
        }
        println(outer)
        return x.size
            // ^ K17005 nested-anonymous-object-write
    }
    return 0
}
