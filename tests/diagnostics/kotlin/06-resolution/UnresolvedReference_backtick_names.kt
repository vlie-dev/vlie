//! tests: K06004 backtick-names
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=933968f1247dcc37
package `in`.sample

import `in`.sample.`a b` as renamed

val `1name` = "quoted"
val `plain` = 1

fun `a b`(`is`: Int): Int = `is`

class `My Class`(val `val`: Int) {
    fun `when`(): Int = `val`
}

val reference = "$`1name` ${plain + `plain`}"
val called = renamed(`is` = 1)
val instance: `My Class` = `My Class`(`val` = 3)
val member = instance.`when`() + instance.`val`
