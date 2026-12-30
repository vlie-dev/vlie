//! tests: K11002 hidden-receiver-property-getter-sibling-near-miss
//! verdict: kotlinc 2.4.20 reject h=b082982e40c6c746 INVISIBLE_REFERENCE@16:37 INVISIBLE_REFERENCE@17:39 INVISIBLE_REFERENCE@19:26 TOO_MANY_ARGUMENTS@24:44 NO_VALUE_FOR_PARAMETER@25:40 INVISIBLE_REFERENCE@30:35 INVISIBLE_REFERENCE@35:28 INVISIBLE_REFERENCE@38:29
// ===== file: api/ProtectedBuilder.kt =====
package api
open class ProtectedBuilder(protected val label: String)
// ===== file: HiddenTop.kt =====
private val secret: String = "hidden"
// ===== file: Use.kt =====
import api.ProtectedBuilder

interface Value<T> { fun get(): T }
class PrivateBuilder(private val label: String)
class VisibleBuilder(val label: String)
open class Base(private val label: String)

fun PrivateBuilder.only(): String = label //~ K04002
fun ProtectedBuilder.only(): String = label //~ K04002
class Child : Base("inner") {
    fun only(): String = label //~ K04002
}

abstract class Owner {
    abstract val label: Value<String>
    fun PrivateBuilder.wrong() = label.get(0) //~ K11002
    fun VisibleBuilder.wrong() = label.get() //~ K11002
}

fun localOnly(): String {
    class Local(private val label: String)
    return with(Local("inner")) { label } //~ K04002
}

fun anonymousOnly(): String {
    val builder = object { private val label: String = "inner" }
    return with(builder) { label } //~ K04002
}

fun lexicalOnly(): String = secret //~ K04002
