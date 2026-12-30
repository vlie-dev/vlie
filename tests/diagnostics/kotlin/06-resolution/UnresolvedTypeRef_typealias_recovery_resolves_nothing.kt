//! tests: K06001 typealias-recovery-resolves-nothing
//! at: K01018@7:22 K01018@9:22 K01018@11:20 K01018@13:21 K01018@15:32
//! verdict: kotlinc 2.4.20 reject h=c3131953929b7205 SYNTAX@7:22 SYNTAX@9:1 SYNTAX@9:1 SYNTAX@9:22 SYNTAX@11:20 UNRESOLVED_REFERENCE@11:21 SYNTAX@11:29 SYNTAX@11:31 SYNTAX@11:38 SYNTAX@11:40 SYNTAX@11:43 SYNTAX@13:21 SYNTAX@13:24 SYNTAX@13:24 SYNTAX@13:25 SYNTAX@13:32 SYNTAX@13:34 SYNTAX@13:35 SYNTAX@13:42 SYNTAX@13:44 SYNTAX@13:47 SYNTAX@13:54 SYNTAX@15:32 UNRESOLVED_REFERENCE@17:19 UNRESOLVED_REFERENCE@19:19
// The type after a missing `=` and the bounds of an alias are recovered
// fragments, with every type inside them, and only the type of a complete
// alias is resolved.
typealias NoEquals   Absent1

typealias Bounded<T> where T : Absent2 = List<T>

typealias Function (argument: Absent4) -> Int

typealias Arguments Map<Absent5, (Absent6) -> Absent7>

typealias BoundedByFunction<T> where T : (Absent8) -> Int = List<T>

typealias Whole = Absent3 //~ K06001 alias-of-unknown-type

fun unrelated(f: (Absent9) -> Int) = f //~ K06001 unknown-type-in-function-type
