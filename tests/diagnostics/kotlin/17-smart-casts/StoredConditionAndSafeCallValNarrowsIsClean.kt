//! verdict: kotlinc 2.4.20 accept h=05e03925befd729f
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
@file:OptIn(kotlin.contracts.ExperimentalContracts::class)
package storedfacts

import java.util.concurrent.ConcurrentHashMap
import kotlin.contracts.contract

fun take(name: String) {}

fun booleanLocal(name: String?) {
    val hasName = name != null
    if (hasName) take(name)
    if (!hasName) return
    take(name)
}

fun explicitBooleanLocal(name: String?) {
    val hasName: Boolean = name != null
    if (hasName == true) take(name)
}

fun chainedBooleanLocal(name: String?) {
    val hasName = name != null
    val missing = !hasName
    if (!missing) take(name)
}

fun contractRequireBooleanLocal(name: String?) {
    val hasName = name != null
    require(hasName)
    take(name)
}

fun typeCheckBooleanLocal(value: Any?) {
    val isText = value is String
    if (isText) take(value)
}

class Kind
class Node(val kind: Kind, val prev: Node?)
fun Node.use() = Unit
object Kinds { val COMMA: Kind = Kind() }

fun storedSafeCallComparison(x: Node?, extra: Boolean) {
    val needed = x?.kind == Kinds.COMMA && extra
    if (needed) x.use()
}

class CId(val name: String) { fun copy(): CId = this }

fun safeCallContractOnStoredLocal(cid: CId?): CId? {
    val n = cid?.name
    if (n.isNullOrEmpty()) return null
    return cid.copy()
}

open class Sym
class ClsSym(val origin: String, val classId: String?) : Sym()

fun Sym?.safeCastStoredLocalEquality(): String? {
    val origin = (this as? ClsSym)?.origin
    if (origin != "A" && origin != "B") return null
    return this.classId
}

fun safeCallOnStoredSafeCallLocal(n: Node?) {
    val before = n?.prev
    before?.run { n.use() }
}

fun nullCheckOnStoredSafeCallMap(ops: ConcurrentHashMap<String, String>?, id: String) {
    val s = ops?.get(id)
    if (s != null) ops.remove(id)
}

fun untypedAliasLocal(x: String?) {
    val copy = x
    if (copy != null) take(x)
}

fun subjectfulWhenBooleanLocal(name: String?) {
    val hasName = name != null
    when (hasName) {
        true -> take(name)
        false -> Unit
    }
    when (hasName) {
        false -> return
        true -> take(name)
    }
}

fun subjectfulWhenAliasAndSafeCall(x: Any?, n: Node?) {
    val copy = x
    when (copy) {
        is String -> take(x)
        else -> Unit
    }
    val before = n?.prev
    when (before) {
        null -> return
        else -> n.use()
    }
}

class HolderBox(val value: String)
val HolderBox?.isPresent: Boolean
    get() {
        contract { returns(true) implies (this@isPresent != null) }
        return this != null
    }

fun storedGetterContract(b: HolderBox?): Int {
    val ok = b.isPresent
    if (ok) return b.value.length
    return 0
}
