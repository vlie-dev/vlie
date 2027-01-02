//! tests: K24002 local-superclass-delegation
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=eb561b156b09f15b
fun demo(): Int {
    open class LocalBase {
        val total: Int
        constructor(a: Int) { total = a }
        constructor(a: Int, b: Int) { total = a + b }
    }
    class LocalSub : LocalBase {
        var extra: Int = 0
        constructor(x: Int) : super(x) { extra = x }
        constructor(x: Int, y: Int) : super(x, y) { extra = y }
        constructor() : this(1, 2) { extra = 3 }
    }
    return LocalSub().total + LocalSub(3).extra
}
