//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a1c08711181ace7e ERROR_SUPPRESSION@3:16
@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")

import kotlin.internal.LowPriorityInOverloadResolution
import kotlin.internal.LowPriorityInOverloadResolution as LowPrio

open class Emitter {
    open fun emit(k: String, p: Boolean = true, b: Boolean = true) {}
}

class Wrapping : Emitter() {
    override fun emit(k: String, p: Boolean, b: Boolean) {}
    fun go() = emit("if")
}

@LowPriorityInOverloadResolution
fun onlyLowPriority(x: Int): Int = x

interface Left
interface Right
class Both : Left, Right

@LowPrio
fun pickLow(x: Left): Int = 1
fun pickLow(x: Right): String = "ok"

@Target(AnnotationTarget.TYPE_PARAMETER)
annotation class OnlyInputTypes

interface CommonBase
class SubOne : CommonBase
class SubTwo : CommonBase

fun <@OnlyInputTypes T> sameFake(a: T, b: T): T = a

fun checkAliasedLowPriorityAndFakeOnlyInputTypes(b: Both, s1: SubOne, s2: SubTwo): Int {
    val picked: String = pickLow(b)
    val joined: CommonBase = sameFake(s1, s2)
    return picked.length + joined.hashCode()
}

class Status(val latest: String, val url: String?)

fun checkStdlibExtremaAndArrayEq(
    values: List<Status>,
    items: List<String>,
    keys: Set<Int>,
    a: Array<String>?,
    b: Array<String>,
): Int {
    val best = values.maxWith(compareBy<Status> { it.latest }.thenBy { it.url })
    val longest = items.maxBy { it.length }
    val maxKey = keys.max()
    val grouped = values.groupBy { it.latest }.mapValues { (_, list) ->
        list.maxWith(compareBy<Status> { it.url.orEmpty() })
    }
    val eq = a == null || a contentDeepEquals b
    val low = onlyLowPriority(1)
    return best.latest.length + longest.length + (maxKey + 1) + grouped.size + low + if (eq) 1 else 0
}
