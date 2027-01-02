fun emptyBodyLoops(flag: Boolean, xs: List<Int>, pairs: List<Pair<Int, Int>>) {
    while (when (flag) { true -> false; false -> false });
    do while (when (flag) { true -> false; false -> false })
    for (x in when (flag) { true -> xs; false -> xs });
    for ((a, b) in when (flag) { true -> pairs; false -> pairs });
    while (flag) when (flag) { true -> Unit; false -> Unit }
    do when (flag) { true -> Unit; false -> Unit } while (flag)
    for (x in xs) when (flag) { true -> Unit; false -> Unit }
}
