//! tests: J01072 void-operand
//! verdict: javac 25.0.5 reject h=6bc4682344c25775 compiler.err.void.not.allowed.here@7:32 compiler.err.void.not.allowed.here@9:27 compiler.err.void.not.allowed.here@11:28
class Operands {
    void none() {}

    void use() {
        String text = "" + none();
//                         ^^^^^^ J01072 void-operand
        int sum = 1 + none();
//                    ^^^^^^ J01072 void-operand
        boolean same = none() == null;
//                     ^^^^^^ J01072 void-operand
    }
}
