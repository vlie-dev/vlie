//! verdict: kotlinc 2.4.20 reject h=b672931fb6da8fae UNRESOLVED_REFERENCE@23:20 UNRESOLVED_REFERENCE@26:48 UNRESOLVED_REFERENCE@33:29 UNRESOLVED_REFERENCE@37:69 UNRESOLVED_REFERENCE@42:62 UNRESOLVED_REFERENCE@43:47 UNRESOLVED_REFERENCE@50:53 UNRESOLVED_REFERENCE@57:59 UNRESOLVED_REFERENCE@58:35 UNRESOLVED_REFERENCE@59:40
//! tests: K06004 implicit-it-in-members-of-a-nested-class
class Box {
    fun size() = 1
}

interface Sizer {
    fun of(): Int
}

fun take(size: (Box) -> Int) {}

fun later(task: () -> Unit) {}

fun members(boxes: List<Box>) {
    boxes.forEach {
        val sizer = object : Sizer {
            val stored = it.size()
            val computed: Int get() = it.size()

            init {
                it.size()
                it.missing() //~ K06004
            }

            override fun of() = it.size() + it.missing() //~ K06004
        }
        sizer.of()
    }
    boxes.forEach {
        class Local {
            fun size() = it.size()
            fun lost() = it.missing() //~ K06004
        }
        Local().size()
    }
    boxes.forEach { object { fun inner() = object { fun size() = it.missing() } } } //~ K06004
}

fun narrowed(values: List<Any?>) {
    values.forEach { if (it is Box) object { fun size() = it.size() } }
    values.forEach { if (it is Box) object { fun lost() = it.missing() } } //~ K06004
    values.forEach { object { fun lost() = it.size() } } //~ K06004
}

fun shadowed(boxes: List<Box>, it: String) {
    object { fun length() = it.length }
    boxes.forEach { object { fun length(it: String) = it.length } }
    boxes.forEach { val it = ""; object { fun length() = it.length } }
    boxes.forEach { object { fun size() = take { it.missing() } } } //~ K06004
    // The lambda's parameter is nearer than the object's own property.
    boxes.forEach { object { val it = ""; fun size() = it.size() } }
}

fun around(boxes: List<Box>) {
    boxes.forEach { later { object { fun size() = it.size() } } }
    boxes.forEach { val task = { object { fun lost() = it.missing() } } } //~ K06004
    later { object { fun lost() = it } } //~ K06004
    val task = { object { fun lost() = it } } //~ K06004
}
