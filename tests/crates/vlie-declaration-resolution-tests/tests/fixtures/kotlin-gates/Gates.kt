// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of tests/fixtures/kotlin-gates.jar, compiled with
// `kotlinc Gates.kt -module-name gates -Xallow-kotlin-package
// -opt-in=kotlin.RequiresOptIn -d ../kotlin-gates.jar`.
// Only the `kotlin` packages can use `@DeprecatedSinceKotlin` and
// `@WasExperimental`, and the second is internal to the standard library.
@file:Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")

package kotlin.gates

@RequiresOptIn
annotation class Marker

class First

class Second

interface Bound

open class Num

open class Gates {
    fun always() {}

    @SinceKotlin("2.3")
    fun since() {}

    @SinceKotlin("2.3")
    @WasExperimental(Marker::class)
    fun experimental() {}

    @Deprecated("")
    @DeprecatedSinceKotlin(warningSince = "1.9", hiddenSince = "2.3")
    fun hidden() {}

    @Deprecated("")
    @DeprecatedSinceKotlin(errorSince = "1.9")
    fun refused() {}

    @SinceKotlin("2.3")
    val property: Int = 1
}

open class Contexts {
    context(a: First) open fun c() {}

    context(a: Second) open fun c() {}

    context(a: First) open fun Second.r(x: Int) {}

    open fun <T> f(a: T) where T : Bound, T : Num {}
}
