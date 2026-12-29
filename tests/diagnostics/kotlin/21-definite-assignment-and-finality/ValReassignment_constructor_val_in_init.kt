//! tests: K21002 constructor-val-in-init
//! verdict: kotlinc 2.4.20 reject h=99d038b02a8b76db VAL_REASSIGNMENT@7:9
// A `var` of the primary constructor can be assigned in an initializer.
class Some(var foo: Int, val bar: Int) {
    init {
        if (foo < 0) foo = 0
        bar = 1 //~ K21002
    }
    val last = run {
        foo = 1
        foo
    }
}
