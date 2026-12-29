//! tests: K11005 library-extension-repeated-named-argument
//! verdict: kotlinc 2.4.20 reject h=323cbb4807555aba ARGUMENT_PASSED_TWICE@3:70
fun joinWithRepeatedName() = listOf(1).joinToString(separator = "a", separator = "b")
                                                                              // ^ K11005
