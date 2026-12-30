//! language-version: 2.2
//! tests: K11003 callable-ref-arity-mismatch
//! tests: K11003 callable-ref-inapplicable
//! varies: a SAM with a declared extension receiver and a suspend reference
//! verdict: kotlinc 2.5.0 reject h=40eb718e30a0941a INAPPLICABLE_CANDIDATE@16:12 INAPPLICABLE_CANDIDATE@17:12 INAPPLICABLE_CANDIDATE@18:12
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun interface ReceiverAction { fun String.run() }
fun take(action: ReceiverAction) {}
fun noArgument() {}
fun wrongArgument(value: Int) {}
suspend fun suspendArgument(value: String) {}

fun invalid() {
    take(::noArgument) //~ K11003 callable-ref-arity-mismatch
    take(::wrongArgument) //~ K11003 callable-ref-inapplicable
    take(::suspendArgument) //~ K11003 callable-ref-inapplicable
}
