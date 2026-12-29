annotation class Ann

fun test() {
    @Ann
    while (2 < 1) {}

    @Ann
    do {} while (2 < 1)

    @Ann
    for (i in 1..2) {}
}
