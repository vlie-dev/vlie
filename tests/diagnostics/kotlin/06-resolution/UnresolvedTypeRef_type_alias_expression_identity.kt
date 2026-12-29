//! tests: K06001 type-alias-expression-identity
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=8f620389557353e1
package aliasuses

class Row(val n: Int) { companion object { val ZERO = Row(0) } }
annotation class Mark
typealias Rows = Row
typealias Side = Int
typealias M = Mark

val a = Rows(1)
val qualified = aliasuses.Rows(2)
val b = Rows.ZERO
val c = Rows::class
val d = Side.MAX_VALUE
@M fun f() {}
