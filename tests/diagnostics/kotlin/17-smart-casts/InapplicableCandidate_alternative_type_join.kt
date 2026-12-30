//! verdict: kotlinc 2.5.0 accept h=973ec61c18064327 UNCHECKED_CAST@90:19
//! expect: none
//! tests: K11003 alternative-type-join
open class W { val next: W? = null }
open class W1 : W()
class W2 : W()
interface Marker

fun want(w: W): W = w

fun either(x: Any): W? {
    if (x is W1 || x is W2) return want(x)
    return null
}

fun eitherNullable(x: Any?): W? {
    if (x is W1 || x is W2) return want(x)
    return null
}

fun intersected(x: Any?): W? {
    if ((x is W1 && x is Marker) || x is W2) return want(x)
    return null
}

fun neither(x: Any?): W? {
    if (x !is W1 && x !is W2) return null
    return want(x)
}

fun commaWhen(x: Any?): W? = when (x) {
    is W1, is W2 -> want(x)
    else -> null
}

fun falseRight(x: W?): W? {
    if (x != null || false) return x.next
    return null
}

fun trueRight(x: W?): W? {
    if (x == null && true) return null
    return x.next
}

fun falseLeft(x: W?): W? {
    if (false || x != null) return x.next
    return null
}

fun trueLeft(x: W?): W? {
    if (true && x == null) return null
    return x.next
}

fun branchExits(x: W?, flag: Boolean): W? {
    if (flag) { x as W1 } else { x as W2 }
    return x.next
}

fun widerBranchExits(x: Any?, flag: Boolean): W {
    if (flag) { x as W1 } else { x as W2 }
    return want(x)
}

open class Box<out T>(val value: T)
class IntBox : Box<Int>(1)
class StrBox : Box<String>("")
interface A { fun a(): Int }
interface B { fun b(): Int }
abstract class C1 : A, B
abstract class C2 : A, B

fun genericJoin(x: Any?): Any? {
    if (x is IntBox || x is StrBox) return x.value
    return null
}

fun genericMixed(x: Any?): Any? {
    if (x is Box<*> || x is StrBox) return x.value
    return null
}

fun multipleInterfaces(x: Any?): Int {
    if (x is C1 || x is C2) return x.a() + x.b()
    return 0
}

fun <T : W> boundedParameter(x: Any?, flag: Boolean): W? {
    if (flag) { x as T } else { x as W2 }
    return x.next
}

fun sharedInterfacesWhen(x: Any?): Int = when (x) {
    is C1, is C2 -> x.a() + x.b()
    else -> 0
}
