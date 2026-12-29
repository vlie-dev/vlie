class Box

fun f() {
    try {
        println()
    } catch (e: Box) {
          // ^ K23001 catch-user-class
    }
}
