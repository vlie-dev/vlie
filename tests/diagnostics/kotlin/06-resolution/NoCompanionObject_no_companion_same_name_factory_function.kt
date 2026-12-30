//! verdict: kotlinc 2.4.20 reject h=65c997aae4b4aaad NO_COMPANION_OBJECT@11:9 NO_COMPANION_OBJECT@16:9
//! tests: K06009 no-companion-same-name-factory-function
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
