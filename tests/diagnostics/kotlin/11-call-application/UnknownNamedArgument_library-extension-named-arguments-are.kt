//! tests: K11004 library-extension-named-arguments-are
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c12fc20e3f53c240
fun joinWithNamedArguments(): String = listOf(1).joinToString(prefix = "[", separator = "a")
