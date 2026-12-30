//! verdict: kotlinc 2.4.20 reject h=c8e9991ca3f5fc6d UNRESOLVED_REFERENCE@3:19 UNRESOLVED_REFERENCE@3:40 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@7:1
//! tests: K06001 unresolved-type-in-param-and-return
fun handle(input: Widget, count: Int): Report {
               // ^^^^^^ K06001
                                    // ^^^^^^ K06001
    val n: Int = count
}
//~^ K20001
