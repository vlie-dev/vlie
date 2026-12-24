// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class A {
    val healthy = "ok"
    val recursive get() = recursive
                       // ^^^^^^^^^ K10001 recursive-getter
    val concatenated = "prefix" + concatenated
                               // ^^^^^^^^^^^^ K10001 recursive-initializer
    val typed: String = typed
                     // ^^^^^ K21001 explicitly-typed-self-read
}

fun read(a: A): Any? = a.recursive
                    // ^^^^^^^^^^^ K10001 read-of-recursive-property

val top get() = top
             // ^^^ K10001 recursive-top-level-getter

fun A.viaExtension(): Any? = recursive
                          // ^^^^^^^^^ K10001 extension-receiver

fun viaWith(a: A): Any? = with<A, Any?>(a) { recursive }
                                          // ^^^^^^^^^ K10001 lambda-receiver

fun viaApply(a: A) = a.apply { println(recursive) }
                                    // ^^^^^^^^^ K10001 lambda-receiver

fun readConcatenated(a: A): Int = a.concatenated.length

class Forward {
    val a = c
         // ^ K21001 uninitialized-forward-read
    val c = "prefix" + c
                    // ^ K10001 recursive-initializer
}

class Counter {
    var count = count + 1
             // ^^^^^ K10001 recursive-initializer
    val later = count
}

class MutualForward {
    val a = b
         // ^ K21001 uninitialized-forward-read
    val b = "prefix" + a
                    // ^ K10001 recursive-initializer
}

fun readCounter(a: Counter, b: Counter?) {
    println(a.count)
    println(b?.count)
    a.count += 1
}
