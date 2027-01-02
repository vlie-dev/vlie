// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The Kotlin source of tests/fixtures/alias-library.jar, compiled with
// `kotlinc . -module-name lib -d out && javac --release 8 -d out jlib/*.java`
// by kotlinc 2.4.20, and packed with `jar --create --file alias-library.jar -C out .`.
package lib

class Shown

class Pair2<A, B>

typealias PublicTop = Shown

private typealias PrivateTop = Shown

internal typealias InternalTop = Shown

@Deprecated("gone", level = DeprecationLevel.HIDDEN)
typealias HiddenTop = Shown

@Deprecated("old")
typealias WarnedTop = Shown

@SinceKotlin("2.2")
typealias NewerTop = Shown

typealias Swapped<A, B> = Pair2<B, A>

typealias Callback<E> = (E) -> Shown

internal class InternalClass

private class PrivateClass

@Deprecated("gone", level = DeprecationLevel.HIDDEN)
class HiddenClass

open class Owner {
    class PublicIn
    private class PrivateIn
    internal class InternalIn
    protected class ProtectedIn

    typealias PublicAlias = Shown
    private typealias PrivateAlias = Shown
    internal typealias InternalAlias = Shown
    protected typealias ProtectedAlias = Shown

    @Deprecated("gone", level = DeprecationLevel.HIDDEN)
    class HiddenIn

    @Deprecated("gone", level = DeprecationLevel.HIDDEN)
    typealias HiddenAlias = Shown

    companion object {
        class InCompanion
        typealias CompanionAlias = Shown
    }
}

interface Face {
    class InFace
}
