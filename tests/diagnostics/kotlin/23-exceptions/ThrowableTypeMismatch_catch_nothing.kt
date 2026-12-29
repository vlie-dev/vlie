fun f() {
    try {
        println()
    } catch (e: Nothing) {
          // ^ K23001 catch-nothing
    }
}
