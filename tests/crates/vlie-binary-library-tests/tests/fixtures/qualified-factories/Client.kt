// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package client
import lib.api.*

fun alias(): IllegalStateException = lib.api.Al("a")
fun viaInterface(): String = lib.api.Inv("a")
fun viaObject(): String = lib.api.Obj("a")
fun viaAbstract(): String = lib.api.AbsInv("a")
fun ordinaryFactory(): Int = lib.api.Inv(1)
fun bareInterface(): String = Inv("a")
fun bareObject(): String = Obj("a")
fun bareAbstract(): String = AbsInv("a")

class Api { fun dup(text: String): String = text }
class Library(val api: Api = Api())
class P
val P.lib: Library get() = Library()
class H(val lib: Library = Library())

fun P.extensionProperty(): Int = lib.api.dup("x").length
fun H.receiverMember(): Int = lib.api.dup("x").length
fun receiverLambda(h: H): Int = with(h) { lib.api.dup("x").length }
val extensionLambda: P.() -> Int = { lib.api.dup("x").length }
