//! tests: K10006 scope-function-receiver-and-it-chain
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=4d365408f7b99deb RETURN_VALUE_NOT_USED_COERCION@65:24
// Nested with/apply/run/also/let/map chains bind `it` and lambda receivers
// once per lambda, and `this`, `this@label`, bare properties and deferred
// lambdas read them innermost receiver first (REQ-8373, REQ-8484).

val shadowedByOuterLambda: String = "top"

class Outer(
    val x: Int,
    val shared: String,
    val maybe: String?,
    val anyVal: Any,
    val shadowedByOuterLambda: Int,
)
class Middle(val y: Int, val shared: Int)
class Item(val z: Int, val name: String)
class Box(val v: Int)

fun nestedWithApply(a: Outer): Int {
    return with(a) {
        apply {
            val v: Int = this@with.x
        }
        x
    }
}

fun explicitLambdaLabel(a: Outer, b: Middle): Int {
    return with(a) outer@{
        b.apply {
            val fromOuter: Int = this@outer.x
            val fromInner: Int = this@apply.y
            val innerThis: Middle = this
            val s: String = this@outer.shared
        }
        x
    }
}

fun nestedScopeChain(a: Outer, b: Middle, items: List<Item>, groups: List<List<String>>): List<Int> {
    return with(a) {
        val t1: Outer = this
        val p1: Int = x
        val s1: String = shared
        b.apply {
            val t2: Middle = this
            val t1b: Outer = this@with
            val p2: Int = y
            val p1b: Int = x
            val s2: Int = shared
            val s1b: String = this@with.shared
        }
        a.run {
            val t3: Outer = this
            val p3: Int = x
            b.also {
                val itMiddle: Middle = it
                val itY: Int = it.y
                val p3b: Int = x
                items.let {
                    val itList: List<Item> = it
                    val p3c: Int = x
                    it.map {
                        val itItem: Item = it
                        val n: String = it.name
                        val fromOuter: Int = this@with.x + this@run.x + x
                        it.z + itItem.z + n.length + fromOuter
                    }
                }
            }
            val nestedLens: List<List<Int>> = groups.map {
                it.map { it.length }
            }
            val outerItInApply: Int = a.let {
                var sum = 0
                b.apply {
                    sum = it.x + y + this.y
                }
                sum
            }
            items.map {
                it.also {
                    val innerIt: Item = it
                    val innerLen: Int = innerIt.name.length
                }.let {
                    val mapped: Int = it.z + x + this.x + this@with.x + outerItInApply + nestedLens.size
                    mapped
                }
            }
        }
    }
}

fun innerClassAndSmartCast(a: Outer): Int {
    return with(a) {
        val len = if (maybe != null) {
            val nonNull: String = maybe
            nonNull.length
        } else {
            0
        }
        val narrowedLen = if (anyVal is String) anyVal.length else 0
        val obj = object {
            fun fromLabel(): Int {
                val outer: Outer = this@with
                return outer.x
            }
            fun fromBare(): Int {
                val shadowed: Int = shadowedByOuterLambda
                return shadowed
            }
        }
        len + narrowedLen + obj.fromLabel() + obj.fromBare()
    }
}

fun deferredLambdaReceiver(cond: Boolean, existing: Box.(Int) -> Int): Box.(Int) -> Int {
    val fn = if (cond) existing else { n -> v + this.v + n }
    return fn
}

class AProp(val x: String)

class EnclosingHost(val x: Int) {
    fun shadowsEnclosingProperty(a: AProp): String {
        return with(a) {
            object {
                fun g(): String {
                    val s: String = x
                    return s
                }
            }.g()
        }
    }
}

open class BaseMaybe(val maybe: String?)
class DerivedMaybe : BaseMaybe(null)

fun inheritedSmartCastInObject(d: DerivedMaybe): Int {
    return with(d) {
        if (maybe != null) {
            object {
                fun len(): Int = maybe.length
            }.len()
        } else {
            0
        }
    }
}

fun takeSuspend(f: suspend Box.(Int) -> Int) {}

fun deferredSuspendLambdaReceiver(
    cond: Boolean,
    existing: suspend Box.(Int) -> Int,
): suspend Box.(Int) -> Int {
    val fn = if (cond) existing else { n -> v + this.v + n }
    takeSuspend(fn)
    return fn
}
