interface Shape

fun Shape(n: Int): Shape = object : Shape {}

fun any(a: Any) {}

fun f() {
    val s = Shape(1)
    any(Shape)
     // ^^^^^ K06009
}

fun g() {
    any(List)
     // ^^^^ K06009
    val a: String.Companion = String
}
