//! tests: K06004 dsl-marker-in-nested-literals
//! verdict: kotlinc 2.4.20 reject h=131b57252a9f0d0e DSL_SCOPE_VIOLATION@50:13 DSL_SCOPE_VIOLATION@58:21 DSL_SCOPE_VIOLATION@66:13 DSL_SCOPE_VIOLATION@91:17 DSL_SCOPE_VIOLATION@100:13
package dsl

@DslMarker
annotation class Html

@Html
open class Tag {
    fun shared() {}
}

class Table : Tag() {
    fun row(build: Row.() -> Unit) {}
    val border = 1
}

class Row : Tag() {
    fun cell(build: Cell.() -> Unit) {}
}

class Cell : Tag() {
    fun text(value: String) {}
}

class Plain {
    fun plain() {}
}

fun table(build: Table.() -> Unit) {}
fun plain(build: Plain.() -> Unit) {}

fun Table.wide() {}
fun <T> T.also2(block: T.() -> Unit) {}

fun nearest() {
    table {
        row {
            cell {
                text("a")
                shared()
            }
        }
    }
}

fun hiddenFunction() {
    table {
        row {
            row {} //~ K06004
        }
    }
}

fun hiddenProperty() {
    table {
        row {
            println(border) //~ K06004
        }
    }
}

fun hiddenExtension() {
    table {
        row {
            wide() //~ K06004
        }
    }
}

fun labeled() {
    table {
        row {
            this@table.row {}
            println(this@table.border)
        }
    }
}

fun unmarkedBetween() {
    table {
        plain {
            row {}
            plain()
        }
    }
}

fun Table.hiddenByLiteral(row: Row) {
    row.also2 {
        println(border) //~ K06004
    }
}

@Html
class Page {
    fun title() {}
    fun build() {
        table {
            title() //~ K06004
        }
    }
}
