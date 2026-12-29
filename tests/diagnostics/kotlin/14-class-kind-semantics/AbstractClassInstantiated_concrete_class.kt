//! expect: none
//! tests: K14031 concrete-class
fun make() {
    val c = Concrete(1)
}

class Concrete(val n: Int)
