import kotlin.system.exitProcess

fun stop() {
    exitProcess(0)
    println()
 // ^ K20003
}
