//! tests: K06008 expect-actual-typealias-identity
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=b003264044eda2dc EXPECT_ACTUAL_CLASSIFIERS_ARE_IN_BETA_WARNING@10:1 EXPECT_ACTUAL_CLASSIFIERS_ARE_IN_BETA_WARNING@11:1 EXPECT_ACTUAL_CLASSIFIERS_ARE_IN_BETA_WARNING@22:1 EXPECT_ACTUAL_CLASSIFIERS_ARE_IN_BETA_WARNING@23:1
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: p/Calls.kt =====
// MODULE: commonMain ->
package p

expect class Token
expect class Box<T>
expect fun use(x: Token)
expect fun create(x: Token): Token
expect fun <T> Box<T>.repeated(): Box<T>

// ===== file: p/Calls.jvm.kt =====
// MODULE: jvmMain -> refines:commonMain
package p

class Impl
class BoxImpl<T>
actual typealias Token = Impl
actual typealias Box<T> = BoxImpl<T>
actual fun use(x: Impl) {}
fun use(x: String): Int = x.length
actual fun create(x: Impl): Impl = x
actual fun <T> BoxImpl<T>.repeated(): BoxImpl<T> = this

fun own(token: Token, box: Box<Int>): Token {
    use(token)
    val independent: Int = use("name")
    val repeated: Box<Int> = box.repeated()
    return create(token)
}

// ===== file: app/Client.kt =====
// MODULE: client -> jvmMain, commonMain
package app

import p.Token
import p.Box
import p.use
import p.create
import p.repeated

fun client(token: Token, box: Box<Int>): Token {
    use(token)
    val independent: Int = use("name")
    val repeated: Box<Int> = box.repeated()
    return create(token)
}
