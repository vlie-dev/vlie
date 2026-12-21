class Box<T> {
    fun use() {
        try {
        } catch (e: T) {
                 // ^ K09014
        }
    }
}
