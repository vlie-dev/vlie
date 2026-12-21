fun <T> f() {
    try {
    } catch (e: T) {
             // ^ K09014
    }
}
