// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
annotation class Generic<T>
open class Base<T> { inner class Inner<U> }

@Generic<in *> //~ K02011 star-projection
class Annotated
fun List<in *>.receiver() {} //~ K02011
class Delegating : Collection<List<out *>> by listOf() //~ K02011
typealias Alias = List<out *> //~ K02011
val twoLevels: Base<in *>.Inner<out *>? = null
//~^ K02011
//~^^ K02011
val function: (List<in *>) -> Unit = {} //~ K02011
fun <T : List<in *>> bound() {} //~ K02011
fun cast(value: Any) = value as? List<in *> //~ K02011
fun repeated(p: List<in in *>) {}
//~^ K02011
//~^^ K02011
//~^^^ K02009
fun conflicting(p: List<in out *>) {}
//~^ K02011
//~^^ K02011
//~^^^ K02010
//~^^^^ K02010
