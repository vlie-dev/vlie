//! tests: K07004 incomplete-classpath
//! workspace-classpath: incomplete
//! compilation: J33061
// No standalone verdict: the workspace has an incomplete classpath.
class Outer {
    val value = 1
    class Nested : Missing() {
        fun read() = value
    }
}
