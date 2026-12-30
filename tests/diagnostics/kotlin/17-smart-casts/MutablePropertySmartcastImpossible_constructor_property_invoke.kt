//! verdict: kotlinc 2.5.0 reject h=f610014b5842f73c SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@7:31 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@23:41
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Mutable(var callback: (() -> Unit)?) {
    init {
        if (callback != null) callback() //~ K17001 implicit-invoke
    }
}

class Fixed(val callback: (() -> Unit)?) {
    init {
        if (callback != null) callback()
    }
}

open class Parent(value: Unit)

class HeaderAndBody(
    var callback: (() -> Unit)?,
    value: Unit = if (callback != null) callback() else Unit,
) : Parent(if (callback != null) callback() else Unit) {
    val initial = if (callback != null) callback() else Unit //~ K17001 implicit-invoke
}
