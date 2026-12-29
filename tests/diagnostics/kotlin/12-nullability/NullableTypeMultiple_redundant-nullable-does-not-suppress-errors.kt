//! verdict: kotlinc 2.4.20 reject h=ba02f9bacc603039 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@6:5 UNRESOLVED_REFERENCE@8:10
//! tests: K12012 redundant-nullable-does-not-suppress-errors
//! tests: K12012 recovery
fun f(a: String??): Int {
//              ^ K12012
    }
//  ^ K20001
fun g(b: Missing) {}
//       ^ K06001
