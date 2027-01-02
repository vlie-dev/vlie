// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package klib

class Ctx
class Recv
class Outer<T> {
    inner class Inner<U>
}

typealias CtxSuspendFn<A, R> = suspend context(Ctx) Recv.(A) -> R
typealias InnerAlias<X> = Outer<X>.Inner<Int>?
private typealias HiddenAlias = String
internal typealias ModuleOnlyAlias = String
