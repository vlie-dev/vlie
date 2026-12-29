//! tests: K18005 declared-operators
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// An operator takes a member or an extension, and an indexed assignment
// needs `set` alone, so a class with no `get` can be written by index.
class Sum
class Board {
    operator fun set(row: Int, column: Int, value: String) {}
    operator fun set(row: Int, value: String) {}
}
class Version(val number: Int) {
    operator fun inc() = Version(number + 1)
    operator fun dec() = Version(number - 1)
}
operator fun Version.compareTo(other: Version) = number - other.number
operator fun Version.compareTo(other: Int) = number - other
operator fun Version.plus(other: Version): Sum = Sum()
operator fun Int.compareTo(other: Version) = this - other.number

fun write(board: Board) {
    board[1] = "row"
    board[1, 2] = "cell"
}
fun <T : Comparable<T>> largest(first: T, second: T): T = if (first < second) second else first
fun compare(a: Version, b: Version): Boolean = a < b && a >= 1 && 2 > b
fun add(a: Version, b: Version): Sum = a + b
fun step(start: Version): Version {
    var version = start
    version++
    --version
    return version
}
