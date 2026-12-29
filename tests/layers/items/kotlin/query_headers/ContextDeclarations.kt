context(logger: Logger, other: Registry)
fun multiple() {}

context(logger: Logger)
val x: Int = 1

fun ordinary(x: Int) {}

context(Logger)
fun legacy() {}

context(Logger, other: Registry)
fun mixed() {}
