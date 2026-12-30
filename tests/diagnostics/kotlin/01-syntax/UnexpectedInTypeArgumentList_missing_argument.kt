//! verdict: kotlinc 2.4.20 reject h=e48e451a118c7a25 SYNTAX@3:17 SYNTAX@3:17 WRONG_NUMBER_OF_TYPE_ARGUMENTS@5:17 SYNTAX@5:22 SYNTAX@5:22 WRONG_NUMBER_OF_TYPE_ARGUMENTS@8:18 SYNTAX@8:19 SYNTAX@8:19 UNRESOLVED_REFERENCE@11:21
// A type argument list names a type in each of its places.
val empty: List<> = listOf(1) //~ K01030 missing-argument

val doubled: Map<Int,, Int> = mapOf(1 to 2) //~ K09002
//~^ K01030 missing-argument

val leading: List<, Int> = listOf(1) //~ K09002
//~^ K01030 missing-argument

val projected: List<out> = listOf(1) //~ K06001
