//! tests: J08001 conditional-operand-joins-enclosing-call
//! verdict: javac 27.0.1.1 reject h=43b5126128123fbb compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@18:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:31
// Each operand of a reference conditional argument is in the invocation's
// context with the conditional's target (JLS 15.25.3), so a diamond and a
// generic call there are solved in the enclosing call's bound set:
// `unbox`'s `E` takes `Number` from `Box`'s bound through both.
class Box<T extends Number> {
    Box() { }
}

class ConditionalOperand {
    static <E extends Number> E unbox(Box<? extends E> box) { return null; }

    static <T extends Number> Box<T> make() { return null; }

    void m(boolean flag) {
        var mixed = unbox(flag ? new Box<>() : make());
        String mixedText = mixed;
//                         ^ J08001 conditional-operand-joins-enclosing-call
        var diamonds = unbox(flag ? new Box<>() : new Box<>());
        String diamondsText = diamonds;
//                            ^ J08001 conditional-operand-joins-enclosing-call
    }
}
