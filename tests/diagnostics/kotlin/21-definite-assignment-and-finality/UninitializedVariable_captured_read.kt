// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A lambda or local function starts from what is assigned where it appears.
fun inLambda() {
    var x: Int
    run { println(x) } //~ K21001 captured-read
}

fun inLocalFunction() {
    val x: Int
    fun show() {
        println(x) //~ K21001 captured-read
    }
    x = 1
    show()
}
