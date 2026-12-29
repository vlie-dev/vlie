//! verdict: kotlinc 2.4.20 accept h=f3d9302fb613ed2c
//! expect: none
// ===== file: model/Box.kt =====
package model

class Box<T>(val value: T)
fun Box<String>.textLength(): Int = value.length

typealias TextBox = Box<String>
typealias TextFactory = (Int) -> Box<String>
typealias Factory<T> = (Int) -> Box<T>

// ===== file: client/Use.kt =====
package client

import model.Box
import model.Factory
import model.TextBox
import model.TextFactory
import model.textLength

fun TextBox.length(): Int = textLength()

fun TextFactory.lengthAt(index: Int): Int = this.invoke(index).textLength()

fun Factory<String>.genericLengthAt(index: Int): Int = invoke(index).textLength()

fun ((Int) -> Box<String>).directLengthAt(index: Int): Int = invoke(index).textLength()

fun local(): Int {
    val box: TextBox = Box("value")
    return box.textLength()
}

fun nullableLocal(input: TextBox?): Int? {
    val box: TextBox? = input
    return box?.textLength()
}
