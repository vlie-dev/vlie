//! verdict: kotlinc 2.4.20 accept h=1b5438f68c9087fb
//! tests: K06008 star-import-tiers
//! expect: none
// Two star imports declare each name, and something decides which one a use
// means: a nearer scope, an import that renames one of them, one that is
// hidden, the only one with the nested class, or the only one with a value.
// ===== file: a.kt =====
package a

class Explicit
class Own
class Renamed
class Outer {
    class OnlyA
}
private class Secret
class Secluded
@Deprecated("gone", level = DeprecationLevel.HIDDEN)
class Hidden
class Parameter
class Member
class Local
class One
class Value
class Text
class String
class Made
// ===== file: b.kt =====
package b

class Explicit
class Own
class Renamed
class Outer {
    class OnlyB
}
class Secret
private class Secluded
class Hidden
class Parameter
class Member
class Local
class One {
    companion object {
        val value = 1
    }
}
val Value = 1
class String
class Made(val count: Int)
fun Made() = 1
// ===== file: own.kt =====
package app

class Own
// ===== file: main.kt =====
package app

import a.*
import a.Explicit
import a.Renamed as First
import b.*
import java.util.*
import kotlin.*
import kotlin.collections.*
import kotlin.jvm.*

fun explicit(value: Explicit): a.Explicit = value
fun own(value: Own) {}
fun renamed(value: Renamed): b.Renamed = value
fun renaming(value: First): a.Renamed = value
fun nestedInA(value: Outer.OnlyA) {}
fun nestedInB(value: Outer.OnlyB) {}
fun secret(value: Secret): b.Secret = value
fun secluded(value: Secluded): a.Secluded = value
fun hidden(value: Hidden): b.Hidden = value
fun <Parameter> parameter(value: Parameter): Parameter = value
fun builtin(value: String): kotlin.String = value
fun collections(value: List<Int>, map: MutableMap<Int, Int>) {}

@Throws(IllegalStateException::class)
fun throws() {}

class Host<Parameter>(val parameter: Parameter) {
    class Member

    fun member(value: Member): Host.Member = value
}

fun body() {
    class Local

    val local: Local = Local()
    val companion: Int = One.value
    val literal = One::class
    val value: Int = Value
    val made: Int = Made()
    val constructed: b.Renamed = Renamed()
    val list = ArrayList<Int>()
}
