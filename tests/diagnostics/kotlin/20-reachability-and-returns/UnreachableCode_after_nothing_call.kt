//! verdict: kotlinc 2.4.20 accept h=fa69fee54413c52a UNREACHABLE_CODE@6:5 UNREACHABLE_CODE@15:5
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
