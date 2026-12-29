//! verdict: kotlinc 2.4.20 accept h=0e7ab23d1323b595
//! expect: none
//! tests: K06004 generic-getter-contract
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

open class Box<T>
class Leaf<T>(val value: T) : Box<T>()

@OptIn(ExperimentalContracts::class)
val <T> Box<T>.isLeaf: Boolean
    get() {
        contract { returns(true) implies (this@isLeaf is Leaf<T>) }
        return this is Leaf<*>
    }

fun read(box: Box<String>): String =
    if (box.isLeaf) box.value else ""

fun readNullable(box: Box<String>?): String =
    if (box?.isLeaf == true) box.value else ""
