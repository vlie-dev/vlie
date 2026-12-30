//! verdict: kotlinc 2.4.20 reject h=0021b18e34304e84 SMARTCAST_IMPOSSIBLE@12:13 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@25:16 ARGUMENT_TYPE_MISMATCH@36:17 INITIALIZER_TYPE_MISMATCH@37:26 ARGUMENT_TYPE_MISMATCH@48:17 INITIALIZER_TYPE_MISMATCH@49:26 ARGUMENT_TYPE_MISMATCH@59:17 ARGUMENT_TYPE_MISMATCH@75:21
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun consume(value: String) = value.length

fun implicitSmartCast() {
    var current: String? = null
    val assign: (String?) -> Unit = { current = it }
    assign("text")
    require(current != null)
    consume(current)
        //  ^^^^^^^ K17005 lambda-write
}

fun implicitInvoke(initial: (() -> Int)?): Int {
    var callback = initial
    if (callback != null) {
        val reset = object : Runnable {
            override fun run() {
                callback = null
            }
        }
        reset.run()
        return callback()
            // ^^^^^^^^^^ K17006 anonymous-object-method-write
    }
    return 0
}

fun assertionResultNeedsTypeTest(initial: Any?) {
    var current: Any? = initial
    val assign: (Any?) -> Unit = { current = it }
    assign("text")
    if (current is String) {
        consume(current!!) //~ K11003
        val text: String = current!! //~ K08001
        println(text)
    }
}

class Holder(val action: () -> Unit)

fun assertionAfterConstructor(initial: Any?) {
    var current: Any? = initial
    val holder = Holder { current = null }
    if (current is String) {
        consume(current!!) //~ K11003
        val text: String = current!! //~ K08001
        println(text)
    }
    holder.action()
}

fun assertionAfterSam(initial: Any?) {
    var current: Any? = initial
    val reset = Runnable { current = null }
    if (current is String) {
        consume(current!!) //~ K11003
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
            val kept = current!!
            consume(kept) //~ K11003
        }
        getBox().later { current = null }
        read()
    }
}
