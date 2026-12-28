// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Subject
interface Box<T> {
    val Subject.action: () -> T
    val Subject.value: T
    val T.checked: T
}
interface IntBox : Box<Int>
fun direct(b: Box<Int>, s: Subject) = with(b) {
    val a: Int = s.action()
    val v: Int = s.value
    val checked: Int = 1.checked
    with(1) { val check: Int = checked }
    with(s) {
        val a: Int = action()
        val v: Int = value
    }
}
fun inherited(b: IntBox, s: Subject) = with(b) {
    val a: Int = s.action()
    val v: Int = s.value
    val checked: Int = 1.checked
    with(1) { val check: Int = checked }
    with(s) {
        val a: Int = action()
        val v: Int = value
    }
}
