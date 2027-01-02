// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The classes of `kotlin-supertypes.jar`, compiled by
// `kotlinc 2.5.0 -d kotlin-supertypes.jar Library.kt`.

package lib

sealed class Sealed

sealed interface SealedFace

open class Open {
    open fun withDefault(a: Int = 1) {}

    open fun withVararg(a: Int = 1, vararg b: Int) {}

    open fun without(a: Int) {}

    fun last() {}

    open fun returning(): Int = 0

    open val readOnly: Int = 0

    open var writable: Int = 0
}

abstract class Abstract {
    abstract fun todo()
}

class Final

enum class Kind { ONE }

annotation class Mark

object Single : Face {
    override fun act() {}
}

interface Face {
    fun act()
}

interface Box<T>

interface TwoActs : Face {
    fun other()
}

open class Components {
    operator fun component1(): Int = 0

    open operator fun component2(): String = ""
}

interface Copied {
    fun copy(a: Int): Any
}

open class WithCompanion(val a: Any?) {
    companion object {
        val shared = 1
    }
}

open class Sub : Open() {
    override fun withDefault(a: Int) {}
}
