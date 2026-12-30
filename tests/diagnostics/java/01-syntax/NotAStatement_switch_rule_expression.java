//! verdict: javac 27.0.1.1 reject h=6406bb23ce37da86 compiler.err.not.stmt@7:23 compiler.err.not.stmt@8:25 compiler.err.not.stmt@9:24
// A rule of a `switch` statement holds a statement expression. A rule of a
// `switch` expression holds any expression.
class Rules {
    void run(int x) {
        switch (x) {
            case 1 -> x; //~ J01073 switch-rule-expression
            case 2 -> x + 1; //~ J01073 switch-rule-expression
            default -> 3; //~ J01073 switch-rule-expression
        }
    }
}
