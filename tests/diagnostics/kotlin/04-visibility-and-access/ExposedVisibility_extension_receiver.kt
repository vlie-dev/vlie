//! verdict: kotlinc 2.4.20 reject h=556a196ddbb5a57b EXPOSED_RECEIVER_TYPE@7:5 EXPOSED_TYPEALIAS_EXPANDED_TYPE@8:11 EXPOSED_TYPE_PARAMETER_BOUND@9:10
//! tests: K04001 extension-receiver
//! tests: K04001 typealias-expansion
//! tests: K04001 type-parameter-bound
private open class Hidden

fun Hidden.expose(): Int = 1 //~ K04001
typealias PublicAlias = Hidden //~ K04001
fun <T : Hidden> bound(value: T) {} //~ K04001
