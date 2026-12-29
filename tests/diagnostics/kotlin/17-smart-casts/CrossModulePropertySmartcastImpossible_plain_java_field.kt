//! expect: none
//! tests: K17007 plain-java-field
class MyWriter : java.io.Writer() {
    override fun write(cbuf: CharArray, off: Int, len: Int) {}
    override fun flush() {}
    override fun close() {}

    fun f(): Any? {
        if (lock != null) {
            return lock
        }
        return null
    }
}
