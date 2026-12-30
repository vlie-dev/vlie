//! tests: K01050 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=c5a517527912bad9 SYNTAX@4:3 SYNTAX@5:24 SYNTAX@6:20 SYNTAX@6:20 SYNTAX@6:21 SYNTAX@7:31
// An annotation without a name, and an empty list, are errors anywhere.
@[] fun emptyList() {} //~ K01050 empty-list
val emptyListOnType: @[] Int = 1 //~ K01050 empty-list-on-type
val nothingOnType: @ = 1 //~ K01050 nothing-on-type
class EmptyTargetedList(@get:[] val x: Int) //~ K01050 empty-targeted-list
fun after() {}
