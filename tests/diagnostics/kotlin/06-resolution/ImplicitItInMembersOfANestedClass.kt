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
