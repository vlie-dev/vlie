//! verdict: kotlinc 2.5.0 reject h=60725edb29015fdf CANNOT_INFER_PARAMETER_TYPE@10:5 CANNOT_INFER_PARAMETER_TYPE@11:19 CANNOT_INFER_PARAMETER_TYPE@12:14 INVISIBLE_REFERENCE@18:5 UNSAFE_CALL@22:10 UNRESOLVED_REFERENCE_WRONG_RECEIVER@28:7
// Near-miss regressions for Kotlin inference, receiver applicability,
// nullable constraints, constructor visibility, and branch arguments.

class Box<T>
fun <T> box(): Box<T> = Box()
fun <T> identity(value: T): T = value

fun unconstrainedBranchFires(flag: Boolean) {
    identity( //~ K10003
        if (flag) box() //~ K10003
        else box(), //~ K10003
    )
}

class Secret private constructor(val x: Int)
fun privateConstructorWithoutInvokeFires() {
    Secret(1) //~ K04002
}

fun nonNullGenericRejectsNullableReceiver(items: List<String>?) {
    items.map { it.length } //~ K12004
}

class Holder<T>
fun Holder<Int>.onlyInts(): Int = 1
fun wrongExtensionReceiverTypeArgFires(h: Holder<String>) {
    h.onlyInts() //~ K06011
}
