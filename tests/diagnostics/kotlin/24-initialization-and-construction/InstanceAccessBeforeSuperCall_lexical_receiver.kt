//! tests: K24005 receiverless-lambda
//! tests: K24005 lexical-binding
//! verdict: kotlinc 2.5.0 reject h=0d9bc3ba7da7d225 INSTANCE_ACCESS_BEFORE_SUPER_CALL@8:30 INSTANCE_ACCESS_BEFORE_SUPER_CALL@16:24 INSTANCE_ACCESS_BEFORE_SUPER_CALL@22:24
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

open class LambdaBase(f: () -> Int)
class Derived : LambdaBase({ x }) { val x = 1 } //~ K24005 receiverless-lambda

class Receiver { val x = 1 }
open class ReceiverBase(f: Receiver.() -> Int)
class Accepted : ReceiverBase({ x }) { val x = 2 }

open class Base(value: Int)
fun later() {
    class Local : Base(x) { val x = 2 } //~ K24005 lexical-binding
    val x = 1
}

fun unrelated() {
    if (true) { val x = 1 }
    class Local : Base(x) { val x = 2 } //~ K24005 lexical-binding
}
