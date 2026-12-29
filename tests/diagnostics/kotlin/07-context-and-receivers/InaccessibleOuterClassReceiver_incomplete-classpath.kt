//! tests: K07004 incomplete-classpath
//! workspace-classpath: incomplete
//! compilation: J33061
class Outer {
    val value = 1
    class Nested : Missing() {
        fun read() = value
    }
}
