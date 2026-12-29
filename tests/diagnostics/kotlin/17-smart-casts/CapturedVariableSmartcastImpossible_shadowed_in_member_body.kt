//! tests: K17005 shadowed-in-member-body
//! expect: none
class Box {
    val size: Int = 0
}

// A write in an anonymous object's method to a local of that method, to a
// local of an object method around it, or to the object's own property
// through `this` reassigns no local of the enclosing function.
fun local(p: Box?): Int {
    var x = p
    if (x != null) {
        val holder = object : Runnable {
            override fun run() {
                var x: Box? = Box()
                x = null
                println(x)
            }
        }
        holder.run()
        return x.size
    }
    return 0
}

fun localOfEnclosingMethod(p: Box?): Int {
    var x = p
    if (x != null) {
        val outer = object : Runnable {
            override fun run() {
                var x: Box? = Box()
                val inner = object : Runnable {
                    override fun run() {
                        x = null
                    }
                }
                inner.run()
                println(x)
            }
        }
        outer.run()
        return x.size
    }
    return 0
}

fun qualifiedMember(p: Box?): Int {
    var x = p
    if (x != null) {
        val holder = object : Runnable {
            var x: Box? = Box()

            override fun run() {
                this.x = null
            }
        }
        holder.run()
        return x.size
    }
    return 0
}
