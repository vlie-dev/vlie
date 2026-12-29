//! verdict: kotlinc 2.4.20 reject h=9eeeca8a398f96a6 INVISIBLE_REFERENCE@11:7 INVISIBLE_REFERENCE@13:7
//! tests: K04002 inaccessible-function-typed-property-call
package p

class Table {
    private val alone: () -> Unit = {}
    private fun gone(): Int = 1
}

fun c(t: Table) {
    t.alone()
    //~^ K04002
    t.gone()
    //~^ K04002
}
