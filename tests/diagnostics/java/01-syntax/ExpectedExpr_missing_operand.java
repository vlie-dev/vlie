//! verdict: javac 25.0.5 reject h=f2513242ea13c2e4 compiler.err.illegal.start.of.expr@6:13 compiler.err.illegal.start.of.expr@7:16 compiler.err.illegal.start.of.expr@8:22 compiler.err.illegal.start.of.expr@9:17 compiler.err.illegal.start.of.expr@10:23 compiler.err.illegal.start.of.expr@14:19 compiler.err.illegal.start.of.expr@15:21 compiler.err.illegal.start.of.expr@16:25 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@17:9 compiler.err.not.stmt@17:10 compiler.err.expected@17:12 compiler.err.illegal.start.of.expr@19:16 compiler.err.illegal.start.of.expr@20:14 compiler.err.illegal.start.of.expr@21:16 compiler.err.illegal.start.of.expr@22:24 compiler.err.unreported.exception.need.to.catch.or.throw@23:9 compiler.err.illegal.start.of.expr@23:15 compiler.err.illegal.start.of.expr@27:22 compiler.err.illegal.start.of.expr@32:27
// Each position that requires an expression reports the one it lacks once,
// and the token in its place stays for the construct around it.
class Operands {
    void conditions(boolean x) {
        if () {} //~ J01008 missing-operand
        while () {} //~ J01008 missing-operand
        do {} while (); //~ J01008 missing-operand
        switch () {} //~ J01008 missing-operand
        synchronized () {} //~ J01008 missing-operand
    }

    void operands(int x, int[] y) {
        x = (int) ; //~ J01008 missing-operand
        x = x > 0 ? ; //~ J01008 missing-operand
        x = x > 0 ? 1 : ; //~ J01008 missing-operand
        y[] = 1; //~ J06007
        //~^ J01006
        use(x, ); //~ J01008 missing-operand
        use(!); //~ J01008 missing-operand
        assert ; //~ J01008 missing-operand
        assert x > 0 : ; //~ J01008 missing-operand
        throw ; //~ J01008 missing-operand
    }

    Runnable lambda() {
        return () -> ; //~ J01008 missing-operand
    }

    Runnable lambdaBlock(boolean x) {
        return () -> {
            if (x) return ]; //~ J01008 missing-operand
            return;
        };
    }

    void use(Object... x) {}
}
