//! verdict: kotlinc 2.4.20 accept h=26d48d9818450059
//! tests: K04002 extension-beside-inaccessible-member
//! expect: none
package p

class Table {
    private val dirty: () -> Unit = {}
    private val mark: Int = 1
    private fun gone(): Int = 1
    private fun top(): Int = 1
}

abstract class Behavior {
    protected fun Table.dirty(): Int = 1
    protected fun Table.mark(): Int = 1
    protected fun Table.gone(): String = ""
}

fun Table.top(): String = ""

class Basic : Behavior() {
    fun a(t: Table): Int = t.dirty()
    fun b(t: Table): Int = t.mark()
    fun c(t: Table): Int = t.gone().length
}

fun d(t: Table): Int = t.top().length

class Vault {
    private val open: () -> Int = { 1 }
    private fun count(): Int = 1

    inner class Door {
        fun peek(v: Vault): Int = v.open() + v.count()
    }

    fun key(): Int = Vault.cut() + Vault.make()

    companion object {
        private val cut: () -> Int = { 1 }
        private fun make(): Int = 1
    }
}

fun Vault.open(): String = ""

fun Vault.count(): String = ""
