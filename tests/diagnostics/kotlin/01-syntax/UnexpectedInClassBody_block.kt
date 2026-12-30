// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Plain {
    { val inBlock: Int = 1 } //~ K01024
    private { } //~ K01024
    val after: Int = "" //~ K08001
}
enum class Entries {
    ONE;
    { } //~ K01024
    val after: Int = "" //~ K08001
}
interface Contract { { } } //~ K01024
val literal = object {
    { } //~ K01024
    val after: Int = "" //~ K08001
}
fun local() {
    fun open(block: () -> Unit) = block()
    open { }
}
