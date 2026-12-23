package p

class Table {
    private val alone: () -> Unit = {}
    private fun gone(): Int = 1
}

fun c(t: Table) {
    t.alone()
    //~^ K04002
    t.gone()
    //~^ K04002
}
