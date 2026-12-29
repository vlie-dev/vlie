//! verdict: kotlinc 2.4.20 reject h=c67d0a542fda0274 CANNOT_INFER_PARAMETER_TYPE@36:9 ARGUMENT_TYPE_MISMATCH@36:14
//! tests: K10005 object-expression-generic-method-bound
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
open class Base {
    fun tag(): Int = 1
}

open class Other {
    fun code(): Int = 2
}

class Unrelated

fun objectExpressionOverloads(b: Base, o: Other): Int {
    val obj = object {
        fun <T : Base> pick(x: T): T {
            val k = x.tag()
            return x
        }
        val separator: Int = 0
        fun <T : Other> pick(tag: Int, x: T): T {
            val c = x.code()
            return x
        }
    }
    val r1 = obj.pick(b)
    val r2 = obj.pick(1, o)
    return r1.tag() + r2.code()
}

fun objectExpressionBoundViolation(u: Unrelated) {
    val obj = object {
        fun <T : Base> pick(x: T): T = x
    }
    obj.pick(u)
    //~^ K10005 object-expression-generic-method-bound
}

fun localClassCtorPropAndGenericExtension(b: Base): Int {
    class Local(val label: Int) {
        val <T : Base> T.label: T
            get() {
                val k = this.tag()
                return this
            }
        fun use(x: Base): Base = x.label
    }
    return Local(0).use(b).tag()
}

val <T : Base> T.wrap: Int
    get() {
        val obj = object {
            fun read(v: T): Int {
                val copy: T = v
                return copy.tag()
            }
        }
        return obj.read(this)
    }
