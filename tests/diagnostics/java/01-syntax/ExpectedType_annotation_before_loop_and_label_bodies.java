//! verdict: javac 27.0.1.1 reject h=8487fcf47bd67c17 compiler.err.illegal.start.of.type@5:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:9 compiler.err.expected@8:14 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:21
// An annotation where a loop's or a label's body starts declares nothing.
class Order {
    void run(boolean open) {
        do @Deprecated while (open);
//                     ^ J01007 annotation-before-a-loop-or-label-body
        if (open) run(open); else @Deprecated
        outer: @Deprecated
//      ^ J06007
//           ^ J01006
        int after = "text";
//                  ^ J08001
    }
}
