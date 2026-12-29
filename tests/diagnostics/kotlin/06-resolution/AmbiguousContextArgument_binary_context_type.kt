//! verdict: kotlinc 2.4.20 accept h=dcec7ce61a2beb44
//! tests: K06017 binary-context-type
//! expect: none
context(logger: java.io.PrintStream)
fun log() {}

context(logger: java.io.PrintStream)
fun use() { log() }
