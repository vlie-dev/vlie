//! tests: J20004 malformed-return-operand
//! verdict: javac 27.0.1.1 reject h=3b3e95f1be4d6329 compiler.err.illegal.char@7:16 compiler.err.not.stmt@7:18 compiler.err.illegal.start.of.expr@13:16 compiler.err.illegal.start.of.expr@18:16 compiler.err.prob.found.req(compiler.misc.missing.ret.val,-)@23:9
// A `return` whose operand javac can't read has a value, an erroneous one.
// Only a `return` with no operand misses its value.
class Main {
    int strayCharacter() {
        return 😀missing;
//~^ J00001
//~^^ J01073
    }

    int closingParenthesis() {
        return );
//~^ J01008
    }

    int operatorWithoutLeftOperand() {
        return = 5;
//~^ J01029
    }

    int noOperand() {
        return;
//      ^^^^^^^ J20004 bare-return-after-failed-parse
    }
}
