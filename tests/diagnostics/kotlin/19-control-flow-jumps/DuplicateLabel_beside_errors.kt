//! verdict: kotlinc 2.4.20 reject h=b61eb1101920465d UNRESOLVED_REFERENCE@6:10 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@9:5
fun f() {
    a@ while (true) { a@ while (true) { break@a }; break@a }
//                    ^ K19008 beside-errors
}
fun g(b: Missing) {}
//       ^ K06001
fun h(): Int {
    }
//  ^ K20001
