//! verdict: kotlinc 2.5.0 reject h=73e7f070bf9fe724 UNSAFE_CALL@11:16 UNSAFE_CALL@12:24 UNSAFE_CALL@13:21
// `T & Any` made nullable is `T?`, so the inferred result of each function is
// null for some call whatever the type argument is.
class Box<T>(val value: T & Any)

fun <U> maybe(value: U): U? = null
fun <T> viaCall(value: T & Any) = maybe(value)
fun <T> viaSafeCall(box: Box<T>?) = box?.value

fun reads(box: Box<String?>?) {
    viaCall("").length //~ K12004 nullable-definitely-non-null-result
    viaCall<String>("").length //~ K12004 nullable-definitely-non-null-result
    viaSafeCall(box).length //~ K12004 nullable-definitely-non-null-result
    viaCall("")?.length
}
