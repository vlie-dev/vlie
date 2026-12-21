class Box {
    class Handle
}

fun grab(b: Box): Any {
    return b.Handle
        // ^^^^^^^^ K06006
}
