class Outer {
    abstract class Nested
}

fun make() {
    Outer.Nested() //~ K14031 nested-class
}
