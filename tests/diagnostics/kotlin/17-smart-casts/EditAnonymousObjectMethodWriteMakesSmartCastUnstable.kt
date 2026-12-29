// ===== file: Reset.kt =====
class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x = p
    if (x != null) {
        val reset = object : Runnable {
            override fun run() {
                x = null
            }
            fun read(): Int = x.size
                           // ^ K17005 anonymous-object-method-write
        }
        reset.run()
        return x.size
            // ^ K17005 anonymous-object-method-write
    }
    return 0
}
// ===== after edit: Reset.kt =====
class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x = p
    if (x != null) {
        val reset = object : Runnable {
            override fun run() {
                x = Box()
            }
            fun read(): Int = x.size
        }
        reset.run()
        return x.size
    }
    return 0
}
// ===== after edit: Reset.kt =====
class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x = p
    if (x != null) {
        val reset = object : Runnable {
            override fun run() {
                x = null
            }
            fun read(): Int = x.size
                           // ^ K17005 anonymous-object-method-write
        }
        reset.run()
        return x.size
    }
    return 0
}
