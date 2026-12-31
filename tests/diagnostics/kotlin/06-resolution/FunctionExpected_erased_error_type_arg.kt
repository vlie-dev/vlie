//! verdict: kotlinc 2.5.0 reject h=ed3de5dded47cdda UNRESOLVED_REFERENCE@4:14 UNRESOLVED_REFERENCE@5:5 UNRESOLVED_REFERENCE@12:16 UNRESOLVED_REFERENCE@13:7
class Box<T>

fun f(b: Box<Missing>) { //~ K06001
    b() //~ K06007
}

class Outer<T> {
    class Nested
}

fun g(o: Outer<Missing>) { //~ K06001
    o.Nested() //~ K06006
}
