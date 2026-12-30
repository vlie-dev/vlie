//! tests: K01001 closed-header
//! tests: K01007 parenthesis-on-next-line
//! tests: K01010 type-on-next-line
//! tests: K01011 while-on-next-line
//! tests: K01020 semicolon-between-declarations
//! tests: K01021 semicolon-alone
//! tests: K01022 operand-on-next-line
//! tests: K01023 type-in-parentheses
//! tests: K01024 separated-entries
//! tests: K01025 empty-block
//! tests: K01026 empty-block
//! tests: K01027 trailing-comma
//! tests: K01029 trailing-comma
//! tests: K01030 trailing-comma
//! tests: K01034 typed-loop-variable
//! tests: K01038 trailing-comma
//! tests: K01039 empty-branch
//! tests: K01045 labeled-loop
//! tests: K01046 guard-with-condition
//! tests: K01048 trailing-comma
//! tests: K01049 trailing-comma
//! tests: K01058 trailing-comma
//! tests: K01061 name-on-next-line
//! tests: K01062 name-on-next-line
//! tests: K01069 arguments-only
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=d895f28801df7d61
// The closest correct code for each mistake in a list, a header or a body.
;
val typeOnNextLine:
    Int = 1
val parenthesizedType: (Int) = 1
val operandOnNextLine =
    1

enum class Entries { FIRST, SECOND; fun member() = ordinal }

fun parameters(a: Int, b: Int,) = a + b
class TypeParameters<T, U,>(val t: T, val u: U)
val typeArguments: Map<Int, String,> = emptyMap()
val functionType: (Int, Int,) -> Int = { a: Int, b: Int, -> a + b }
val arguments = parameters(1, 2,)
fun indices(table: List<Int>) = table[1,]
fun destructuring(pair: Pair<Int, Int>): Int { val (a, b,) = pair; return a + b }

fun headers(flag: Boolean, list: List<Int>) {
    if
        (flag) println(1)
    do println(2)
    while (flag)
    for (x: Int in list) println(x)
}

fun bodies(x: Any, flag: Boolean) {
    ; println(1) ;
    if (flag) ; else println(2)
    when (x) { 1 -> {} else -> {} }
    when (x) { is Int if flag -> println(3) else -> println(4) }
    label@ while (flag) break@label
}

fun names(text: String?): Int? {
    println("a".
        length)
    return text?.
        length
}
