fun f() {
    a@ while (true) { a@ while (true) { break@a }; break@a }
//                    ^ K19008
}
fun g(b: Missing) {}
//       ^ K06001
fun h(): Int {
    }
//  ^ K20001
