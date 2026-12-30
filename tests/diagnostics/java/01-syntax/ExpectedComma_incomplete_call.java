//! verdict: javac 27.0.1.1 reject h=1de94e1f7c126113 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:9 compiler.err.expected2@8:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:16 compiler.err.illegal.start.of.expr@12:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:21
// A call left open ends at the first token no argument list holds.
class Order {
    int total(int count) { return count; }

    void run() {
        total(1,
        String label = 1;
//      ^ J08006
//             ^ J01005 incomplete-call
//             ^ J06004
        total(;
//            ^ J01008
        int after = "text";
//                  ^ J08001
    }
}
