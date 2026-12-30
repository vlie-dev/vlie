//! tests: K01024 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=1df2cee848cd75ae SYNTAX@4:23 SYNTAX@4:24 SYNTAX@5:51
// The entries of an enum have commas between them and a `;` after them.
enum class NoComma { X Y } //~ K01024 no-comma
enum class NoSemicolon { X //~ K01024 no-semicolon
    fun member() {}
}
enum class Trailing { X, Y, }
fun after() {}
