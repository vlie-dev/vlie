//! tests: K11004 library-extension-unknown-named-argument
//! verdict: kotlinc 2.4.20 reject h=29700290e640dbbe NAMED_PARAMETER_NOT_FOUND@3:52
fun joinWithUnknownName() = listOf(1).joinToString(sep = "a")
                                                      // ^ K11004
