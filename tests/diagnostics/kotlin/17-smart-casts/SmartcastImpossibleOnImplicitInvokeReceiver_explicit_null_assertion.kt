//! verdict: kotlinc 2.5.0 accept h=352a4c95fb176760 UNNECESSARY_NOT_NULL_ASSERTION@46:24 RETURN_VALUE_NOT_USED@70:19 RETURN_VALUE_NOT_USED@91:9 UNNECESSARY_NOT_NULL_ASSERTION@99:24
//! tests: K17005 nullable-use
//! tests: K17006 explicit-null-assertion
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun consume(value: String) = value.length

fun assertion() {
    var current: String? = null
    val assign: (String?) -> Unit = { current = it }
    assign("text")
    require(current != null)
    consume(current!!)
}

fun explicitInvoke(initial: (() -> Int)?): Int {
    var callback = initial
    if (callback != null) {
        val reset = object : Runnable {
            override fun run() {
                callback = null
            }
        }
        reset.run()
        return callback!!()
    }
    return 0
}

fun assertionAfterTypeTest(initial: Any?) {
    var current: Any? = initial
    val assign: (Any?) -> Unit = { current = it }
    assign("text")
    if (current is String) {
        println(current!!)
        val kept: Any = current!!
        println(kept)
    }
}

fun stableAssertionBeforeCapture(initial: Any?) {
    var current: Any? = initial
    if (current is String) {
        consume(current!!)
    }
    val assign: (Any?) -> Unit = { current = it }
    assign(null)
}

class Holder(val action: () -> Unit)

fun assertionAfterConstructor(initial: Any?) {
    var current: Any? = initial
    val holder = Holder { current = null }
    if (current is String) {
        println(current!!)
        val kept = current!!
        println(kept)
    }
    holder.action()
}

fun assertionAfterSam(initial: Any?) {
    var current: Any? = initial
    val reset = Runnable { current = null }
    if (current is String) {
        println(current!!)
        current!!.toString()
    }
    reset.run()
}

class LaterBox {
    fun later(action: () -> Unit) = action()
}

fun getBox(): LaterBox = LaterBox()

fun assertionBeforeLaterCapture(initial: Any?) {
    var current: Any? = initial
    if (current is String) {
        val read = {
            println(current!!)
            val kept = current!!
            println(kept)
            current!!.toString()
        }
        getBox().later { current = null }
        read()
    }
}

fun stableAssertionInPlace(initial: Any?) {
    var current: Any? = initial
    run { current = initial }
    if (current is String) {
        consume(current!!)
    }
}
