//! verdict: javac 27.0.1.1 reject h=6ec1b6b8582e08dc compiler.err.already.defined(-,kindname.variable)@8:16 compiler.err.already.defined(-,kindname.variable)@15:20
// JLS 6.4: a local may not be declared where a pattern variable of its name
// is in scope, after an `if` that introduces it into the rest of the block or
// inside the branch that sees it.
class C {
    int afterIf(Object o) {
        if (!(o instanceof String s)) return 0;
        String s = "";
//~^ J05005 local-redeclares-pattern-variable
        return 1;
    }

    int inThen(Object o) {
        if (o instanceof String s) {
            String s = "";
//~^ J05005 local-redeclares-pattern-variable
        }
        return 1;
    }
}
