fun outer() {
    listOf(1, 2, 3).forEach label@{
        if (it == 2) return@label
        println(it)
    }
}

fun outerNoValue(): String {
    run {
        return@run
    }
    return "ok"
}
