//! tests: K11003 implicit-receiver-function-property-refused
//! verdict: kotlinc 2.4.20 reject h=4230d8eb47c0cdfd UNRESOLVED_REFERENCE_WRONG_RECEIVER@16:28 CANNOT_INFER_PARAMETER_TYPE@20:5 UNRESOLVED_REFERENCE@20:24 UNRESOLVED_REFERENCE_WRONG_RECEIVER@25:13 UNRESOLVED_REFERENCE_WRONG_RECEIVER@30:30 UNRESOLVED_REFERENCE_WRONG_RECEIVER@34:44
//! language-version: 2.0
class Near

class Other {
    val generic: List<Long>.(Int) -> Near = { Near() }
}

class Holder {
    val generic: List<String>.(Int) -> Near = { Near() }
    private val hidden: String.(Int) -> Near = { Near() }
}

fun genericReceiver(holder: Holder, numbers: List<Int>) {
    with(holder) { numbers.generic(1) } //~ K06011
}

fun hiddenProperty(holder: Holder) {
    with(holder) { "x".hidden(1) } //~ K06004
}

fun genericLocalValue(numbers: List<Int>) {
    val generic: List<String>.(Int) -> Near = { Near() }
    numbers.generic(1) //~ K06011
}

fun propertyAndLocalValue(holder: Holder) {
    val generic: List<Long>.(Int) -> Near = { Near() }
    with(holder) { listOf(1).generic(1) } //~ K06011
}

fun twoProperties(holder: Holder, other: Other) {
    with(holder) { with(other) { listOf(1).generic(1) } } //~ K06011
}
