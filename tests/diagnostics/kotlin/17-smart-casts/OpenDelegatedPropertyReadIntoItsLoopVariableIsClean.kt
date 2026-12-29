//! tests: K17004 loop-variable-write
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=476af4c67b020d3b
interface Api {
    val outer: Transaction?
}

interface JdbcApi : Api {
    override val outer: JdbcTransaction?
}

abstract class Transaction : Api

open class JdbcTransaction(private val impl: JdbcApi) : Transaction(), JdbcApi by impl

class ThreadLocalTransaction(override val outer: JdbcTransaction?) : JdbcApi {
    val savepointName: String
        get() {
            var level = 0
            var current = outer
            while (current?.outer != null) {
                level++
                current = current.outer
            }
            return "savepoint_$level"
        }
}
