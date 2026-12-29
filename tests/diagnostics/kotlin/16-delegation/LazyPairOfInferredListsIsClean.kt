//! tests: K16007 incomplete-lambda-result
//! varies: the lambda's result is an infix generic call with inferred arguments.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2ca1fe0cf67cbd97
open class Column<T>

class Source(val columns: List<Column<*>>)

class Link<T>(private val source: Source, private val own: Column<T>, private val joined: Boolean) {
    private val columnsAndSource by lazy {
        val columns = (source.columns + (if (!joined) source.columns else emptyList()) - own).distinct() + own

        columns to source
    }

    fun names(): Int {
        val (columns, from) = columnsAndSource
        return columns.size + from.columns.size
    }
}
