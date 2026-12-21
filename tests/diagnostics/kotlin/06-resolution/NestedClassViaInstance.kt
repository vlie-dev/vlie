class Outer {
    class Nested
}

fun use1(o: Outer) {
    o.Nested
 // ^^^^^^^^ K06006
}
