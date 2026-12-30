//! tests: K11004 library-extension-named-arguments-are
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=c12fc20e3f53c240
fun joinWithNamedArguments(): String = listOf(1).joinToString(prefix = "[", separator = "a")
