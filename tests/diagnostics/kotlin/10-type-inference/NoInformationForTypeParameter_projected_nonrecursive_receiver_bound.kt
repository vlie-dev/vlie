//! tests: K10003 projected-nonrecursive-receiver-bound
//! verdict: kotlinc 2.5.0 reject h=ef3a8b846dfb3a6f CANNOT_INFER_PARAMETER_TYPE@5:14 CANNOT_INFER_PARAMETER_TYPE@6:15
class Holder<G> { fun <T : G> element(): T = TODO() }
fun ordinary(receiver: Holder<String>, projected: Holder<*>) {
    receiver.element() //~ K10003
    projected.element() //~ K10003
}
