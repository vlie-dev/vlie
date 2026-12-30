//! tests: K17001 named-nullable-argument
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=77cb7ce36a208481
class NamedBox(var value: String?)
class NamedToken(val offset: Int, val value: String?)
fun acceptNamed(offset: Int, value: String?) {}

fun namedConstructor(b: NamedBox): NamedToken? {
    if (b.value != null) return NamedToken(value = b.value, offset = 0)
    return null
}

fun namedCall(b: NamedBox) {
    if (b.value != null) acceptNamed(value = b.value, offset = 0)
}
