//! verdict: kotlinc 2.4.20 reject h=b35afadbc8015871 DSL_SCOPE_VIOLATION@47:13 DSL_SCOPE_VIOLATION@48:13 DSL_SCOPE_VIOLATION@49:21 DSL_SCOPE_VIOLATION@50:13 DSL_SCOPE_VIOLATION@59:13 DSL_SCOPE_VIOLATION@60:21 DSL_SCOPE_VIOLATION@77:13 DSL_SCOPE_VIOLATION@119:29 DSL_SCOPE_VIOLATION@130:42 DSL_SCOPE_VIOLATION@138:17 DSL_SCOPE_VIOLATION@143:21
package dsl

@DslMarker
annotation class Html

@DslMarker
annotation class Other

@Html
open class Tag

class Table : Tag() {
    var border = 1
    val handler: () -> Unit = {}
    fun row(build: Row.() -> Unit) {}
    fun Row.special() {}
    val Row.width: Int get() = 1

    companion object {
        fun shared() {}
        const val LIMIT = 1
    }
}

class Row : Tag() {
    val own = 1
    fun cell(build: Row.() -> Unit) {}
}

@Other
class Chart {
    fun bar() {}
}

fun table(build: Table.() -> Unit) {}
fun chart(build: Chart.() -> Unit) {}
fun footer() {}

val Table.wide: Int get() = border

fun Table.footer() {}

fun properties() {
    table {
        row {
            border = 2 //~ K06004
            border++ //~ K06004
            println(wide) //~ K06004
            handler() //~ K06004
            println(own)
        }
    }
}

fun memberExtensions() {
    table {
        row {
            special() //~ K06004
            println(width) //~ K06004
        }
    }
}

fun constructors() {
    table {
        row {
            Table()
            Table.shared()
        }
    }
}

fun outward() {
    table {
        row {
            footer() //~ K06004
        }
    }
}

fun otherMarker() {
    table {
        chart {
            row {}
            bar()
        }
    }
}

fun same() {
    table {
        row {
            cell {
                println(own)
                cell {}
            }
        }
    }
}

fun localValue() {
    table {
        val border = "a"
        row {
            println(border)
            val copy = this@table.border
            println(copy)
        }
    }
}

fun anonymous() {
    table {
        row {
            val task = object : Runnable {
                override fun run() {
                    println(own)
                    println(border) //~ K06004
                }
            }
            task.run()
        }
    }
}

fun nestedCall() {
    table {
        row {
            println(listOf(1).map { it + border }) //~ K06004
        }
    }
}

class Page : Tag() {
    val title = "a"
    fun Row.fill() {
        println(title) //~ K06004
        println(own)
    }
    fun open() {
        table {
            println(title) //~ K06004
            println(this@Page.title)
        }
    }
}
