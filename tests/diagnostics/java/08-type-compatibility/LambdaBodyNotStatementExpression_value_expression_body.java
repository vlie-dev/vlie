//! tests: J08019 value-expression-body
//! tests: J08019 parenthesized-statement-expression
//! verdict: javac 27.0.1.1 reject h=51b13ad3766c9615 compiler.err.prob.found.req(compiler.misc.stat.expr.expected,-)@12:32 compiler.err.prob.found.req(compiler.misc.stat.expr.expected,-)@14:36 compiler.err.prob.found.req(compiler.misc.stat.expr.expected,-)@16:39
class Tasks {
    int next() {
        return 1;
    }

    int count;

    void run() {
        Runnable sum = () -> 1 + 1;
//~^ J08019 value-expression-body
        Runnable call = () -> (next());
//~^ J08019 parenthesized-statement-expression
        Runnable store = () -> (count = 2);
//~^ J08019 parenthesized-statement-expression
    }
}
