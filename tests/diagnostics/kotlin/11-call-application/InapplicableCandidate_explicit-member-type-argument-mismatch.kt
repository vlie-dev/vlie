//! verdict: kotlinc 2.4.20 reject h=9b98860436fead9d ARGUMENT_TYPE_MISMATCH@9:27
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Receiver {
    fun <T> take(value: T): T = value
}

fun use(receiver: Receiver) {
    receiver.take<String>(1) //~ K11003 explicit-member-type-argument-mismatch
    receiver.take<String>("text")
}
