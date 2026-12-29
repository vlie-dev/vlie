//! verdict: javac 27.0.1.1 reject h=67226ccf8cd2e232 compiler.err.illegal.start.of.expr@4:17 compiler.err.illegal.start.of.expr@6:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:16
// Only a type follows an annotation in an expression.
class Order {
    int count = @Deprecated 5;
//              ^ J01008 annotation-before-a-value
    int next = @Deprecated ;
//                         ^ J01008
    int last = "text";
//             ^ J08001
}
