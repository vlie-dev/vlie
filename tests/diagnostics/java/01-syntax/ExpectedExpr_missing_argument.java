//! verdict: javac 27.0.1.1 reject h=8e060bd1ba7a695f compiler.err.illegal.start.of.expr@10:18 compiler.err.illegal.start.of.expr@12:15 compiler.err.illegal.start.of.expr@14:19 compiler.err.illegal.start.of.expr@14:20 compiler.err.illegal.start.of.expr@17:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:21
// A missing argument is still one of the call's, so the call has as many
// arguments as its method takes.
class Order {
    int total(int count, int price) { return count * price; }

    Order(int count) {}

    void run() {
        total(1, );
//               ^ J01008 missing-argument
        total(, 2);
//            ^ J01008
        new Order(,);
//                ^ J01008
//                 ^ J01008
        total(* 3, 2);
//            ^ J01029
        int after = "text";
//                  ^ J08001
    }
}
