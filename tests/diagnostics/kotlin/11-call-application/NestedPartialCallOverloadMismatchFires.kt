//! verdict: kotlinc 2.4.20 reject h=70ab54e6b5d58180 NONE_APPLICABLE@17:5 CANNOT_INFER_PARAMETER_TYPE@18:15 UNRESOLVED_REFERENCE@18:21
//! tests: K11003 nested-partial-call-match
//! tests: K11003 nested-partial-call-unknown-child
class Alpha
class Beta
class Box<T>(var value: T)

fun <T> boxOf(x: T): Box<T> = Box(x)

@JvmName("acceptBoxBeta")
fun acceptBox(b: Box<Beta>) {}
@JvmName("acceptBoxInt")
fun acceptBox(b: Box<Int>) {}

fun test(a: Alpha, b: Beta) {
    acceptBox(boxOf(b))
    acceptBox(boxOf(a)) //~ K11003 nested-partial-call-mismatch
    acceptBox(boxOf(missing)) //~ K06004
}
