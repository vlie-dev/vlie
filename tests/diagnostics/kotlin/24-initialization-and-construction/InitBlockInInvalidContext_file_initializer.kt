//! tests: K24001 file-initializer
//! verdict: kotlinc 2.4.20 reject h=de9f14cf14594323 SYNTAX@3:1 FUNCTION_DECLARATION_WITH_NO_NAME@3:6 SYNTAX@3:6
init {} //~ K24001 file-initializer
class Valid { init {} }
