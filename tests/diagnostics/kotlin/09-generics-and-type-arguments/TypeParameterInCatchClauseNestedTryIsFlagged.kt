fun <E> g() {
    try {
        try {
        } catch (e: E) {
                 // ^ K09014
        }
    } catch (e: RuntimeException) {
    }
}
