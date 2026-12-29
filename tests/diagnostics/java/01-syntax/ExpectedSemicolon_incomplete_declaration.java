//! verdict: javac 27.0.1.1 reject h=5d0a55d7a06218c3 compiler.err.expected@4:14 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:20 compiler.err.expected@11:12 compiler.err.not.stmt@13:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:21 compiler.err.expected@20:9 compiler.err.expected@22:5 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:16
// Each declaration keeps the parts it has, so the ones after it are checked.
class Order {
    int count
//           ^ J01001 incomplete-declaration
    String label = 1;
//                 ^ J08001

    void run() {
        final
        int = 3;
//         ^ J01006
        String
//      ^ J01073
        ;
        int after = "text";
//                  ^ J08001
    }

    void
//      ^ J01019
    int last = "text";
//  ^ J01022
//             ^ J08001
}
