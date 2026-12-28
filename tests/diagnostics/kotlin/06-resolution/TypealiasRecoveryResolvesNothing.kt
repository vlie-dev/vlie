//! at: K01018@6:22 K01018@8:22 K01018@10:20 K01018@12:21 K01018@14:32
//! verdict: kotlinc 2.4.20 reject h=c3131953929b7205 SYNTAX@6:22 SYNTAX@8:1 SYNTAX@8:1 SYNTAX@8:22 SYNTAX@10:20 UNRESOLVED_REFERENCE@10:21 SYNTAX@10:29 SYNTAX@10:31 SYNTAX@10:38 SYNTAX@10:40 SYNTAX@10:43 SYNTAX@12:21 SYNTAX@12:24 SYNTAX@12:24 SYNTAX@12:25 SYNTAX@12:32 SYNTAX@12:34 SYNTAX@12:35 SYNTAX@12:42 SYNTAX@12:44 SYNTAX@12:47 SYNTAX@12:54 SYNTAX@14:32 UNRESOLVED_REFERENCE@16:19 UNRESOLVED_REFERENCE@18:19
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
