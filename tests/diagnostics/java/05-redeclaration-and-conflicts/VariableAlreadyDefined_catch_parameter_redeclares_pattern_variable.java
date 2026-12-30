//! tests: J05005 catch-parameter-redeclares-pattern-variable
//! verdict: javac 27.0.1.1 reject h=f6bb7f916bc68dac compiler.err.already.defined(-,kindname.variable)@11:44 compiler.err.already.defined(-,kindname.variable)@23:35
// JLS 6.4: an exception parameter may not be declared where a pattern
// variable of its name is in scope, inside the branch that sees it or after
// an `if` that introduces it into the rest of the block.
class C {
    int inThen(Object o) {
        if (o instanceof RuntimeException e) {
            try {
                throw e;
            } catch (IllegalStateException e) {
//~^ J05005 catch-parameter-redeclares-pattern-variable
                return 1;
            }
        }
        return 0;
    }

    int afterIf(Object o) {
        if (!(o instanceof String s)) return 0;
        try {
            return s.length();
        } catch (RuntimeException s) {
//~^ J05005 catch-parameter-redeclares-pattern-variable
            return 1;
        }
    }
}
