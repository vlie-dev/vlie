fun f() {
    try {
        println()
    } catch (e: Throwable?) {
          // ^ K23001 catch-nullable
    }
}
