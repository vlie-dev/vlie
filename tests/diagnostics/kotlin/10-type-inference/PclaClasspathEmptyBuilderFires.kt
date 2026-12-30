//! verdict: kotlinc 2.4.20 reject h=5606aa1a6712475e CANNOT_INFER_PARAMETER_TYPE@12:14 CANNOT_INFER_PARAMETER_TYPE@13:15 INITIALIZER_TYPE_MISMATCH@20:29 CANNOT_INFER_PARAMETER_TYPE@27:14 CANNOT_INFER_PARAMETER_TYPE@35:14
// Regression for #667 and #2392: lifting the bytecode-callee gate lets
// classpath builders with no type information report K10003, directional
// reverse expected-type constraints catch K08001 contradictions, and passing
// the builder receiver to an unconstrained parameter (`Any?` or `Collection<*>`)
// leaves the type parameter unconstrained (K10003).
class UnrelatedBox(val count: Int)
fun unrelated(x: Any?): UnrelatedBox = UnrelatedBox(0)
fun takeCollection(x: Collection<*>): Int = x.size

fun emptyClasspathBuilders() {
    val xs = buildList {} //~ K10003
    val seq = sequence {} //~ K10003
    xs.hashCode() + seq.hashCode()
}

fun reverseExpectedTypeContradiction() {
    val bad = buildList {
        add(1)
        val s: CharSequence = get(0) //~ K08001
        s.length
    }
    bad.size
}

fun unrelatedFieldReadDoesNotConsumeBuilderReceiver() {
    val xs = buildList { //~ K10003
        val n: Int = unrelated(this).count
        n
    }
    xs.size
}

fun starProjectedCollectionArgDoesNotConstrainBuilderReceiver() {
    val xs = buildList { //~ K10003
        takeCollection(this)
    }
    xs.size
}
