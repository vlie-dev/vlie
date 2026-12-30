//! verdict: javac 27.0.1.1 reject h=8140b5e85cf72426 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:19 compiler.err.expected@3:23 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:23 compiler.err.expected@7:27 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@10:23 compiler.err.expected@10:29
class Foo {
    Runnable r = (123) -> {};
//                ^^^ J08001
//                    ^ J01001 parenthesized-operand-before-arrow
    void m() {
        Runnable s = ("x") -> 1;
//                    ^^^ J08001
//                        ^ J01001 parenthesized-operand-before-arrow
        Runnable t = (x + 1) -> {};
//                    ^ J06004
//                          ^ J01001 parenthesized-operand-before-arrow
    }
}
