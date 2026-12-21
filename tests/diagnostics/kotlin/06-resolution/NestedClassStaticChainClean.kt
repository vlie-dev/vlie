//! expect: none
class Outer {
    class Middle {
        class Leaf
    }
}

fun use(): Any {
    return Outer.Middle.Leaf
}
