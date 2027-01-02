// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The Kotlin source of tests/fixtures/jvm-library.jar, compiled with
// `kotlinc . -module-name lib -d out && javac --release 8 -d out jlib/*.java`
// by kotlinc 2.4.20, and packed with `jar --create --file jvm-library.jar -C out .`.
package lib

@JvmInline value class Id(val raw: Int)
@JvmInline value class Name(val raw: String)
@JvmInline value class Nested(val raw: Name)
@JvmInline value class Listed<T>(val raw: List<T>)
@JvmInline value class Bounded<T : CharSequence>(val raw: T)
@JvmInline value class Chained<T : U, U : CharSequence>(val raw: T)

interface Out<out T>
interface In<in T>
interface Same<T>

class Final
open class Open

interface Source<T> {
    fun get(): T
    val value: T
    fun plain(): Int
}

open class Numbers {
    open fun number(): Number = 1
    open fun plain(): Int = 1
    open fun maybe(): Int? = 1
    open val value: Number = 1
    open val same: Int = 1

    protected open fun <T : Number> bounded(x: T) {}
    open fun <T : CharSequence> bounded(x: T) {}

    protected open var family: Int = 1
    open var narrowed: Int = 1
        protected set
    internal open fun module() {}
}
