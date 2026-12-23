fun use(value: Int) {}

fun afterReturn(): Int {
    val before: Int
    return 1
    use(before)
}

fun afterEveryArmJumps(flag: Boolean): Int {
    val x: Int
    when (flag) {
        true -> return 0
        else -> return 1
    }
    return x
}
