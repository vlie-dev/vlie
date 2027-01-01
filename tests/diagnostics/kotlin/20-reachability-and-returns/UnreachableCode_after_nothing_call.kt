//! enable: K20003
//! verdict: kotlinc 2.5.0 accept h=9d8e71f69cf1c1b6
import kotlin.system.exitProcess

fun stop() {
    exitProcess(0)
    println()
 // ^ K20003 after-nothing-call
}

fun localBreak() {
    run {
        while (true) { break }
        error("")
    }
    println() //~ K20003 after-nothing-call
}
