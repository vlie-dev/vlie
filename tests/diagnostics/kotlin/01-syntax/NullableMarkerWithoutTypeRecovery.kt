//! language-version: 2.5
//! verdict: kotlinc 2.5.0 reject h=ea23119953381028 SYNTAX@4:15 SYNTAX@4:15 SYNTAX@5:20 SYNTAX@5:20 SYNTAX@6:22 SYNTAX@6:22 INITIALIZER_TYPE_MISMATCH@7:19
// A `?` with no type before it is one fault, and what follows is kept.
val property: ? = 1 //~ K01010 question-mark-without-type
val argument: List<?> = listOf(1) //~ K01030 question-mark-without-type
fun parameter(value: ?) {} //~ K01010 question-mark-without-type
val after: String = 1 //~ K08001
