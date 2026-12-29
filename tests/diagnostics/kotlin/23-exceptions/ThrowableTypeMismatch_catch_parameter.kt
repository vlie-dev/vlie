fun f() {
    try {
        println()
    } catch (e: String) {
          // ^ K23001 catch-parameter
    }
}
