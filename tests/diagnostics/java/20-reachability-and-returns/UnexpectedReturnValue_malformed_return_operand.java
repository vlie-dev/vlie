//! tests: J20005 malformed-return-operand
//! verdict: javac 27.0.1.1 reject h=647785d5779119b7 compiler.err.illegal.char@5:16 compiler.err.not.stmt@5:18 compiler.err.illegal.start.of.expr@11:16 compiler.err.illegal.start.of.expr@16:16 compiler.err.illegal.char@21:16 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@26:16 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@31:18 compiler.err.illegal.start.of.expr@31:20 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@37:16 compiler.err.dot.class.expected@37:19
class Main {
    void strayCharacter() {
        return 😀missing;
//~^ J00001
//~^^ J01073
    }

    void closingParenthesis() {
        return );
//~^ J01008
    }

    void operatorWithoutLeftOperand() {
        return = 5;
//~^ J01029
    }

    Main() {
        return #;
//~^ J00001
    }

    void value() {
        return 1;
//      ^^^^^^^^^ J20005 value-return-after-failed-parse
    }

    void operandWithAFaultInside() {
        return 1 + ;
//~^ J20005
//~^^ J01008
    }

    void typeForAValue() {
        return int;
//~^ J20005
//~^^ J01089
    }
}
