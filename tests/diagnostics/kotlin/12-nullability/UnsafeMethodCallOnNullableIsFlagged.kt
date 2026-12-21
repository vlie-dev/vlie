class Box {
    fun open(): Int = 0
}

fun use(b: Box?): Int = b.open()
                     // ^ K12004
