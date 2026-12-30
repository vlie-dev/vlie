//! verdict: javac 27.0.1.1 reject h=cc630d0420522368 compiler.err.already.defined(-,kindname.variable)@8:34 compiler.err.already.defined(-,kindname.variable)@15:33
// JLS 6.4: a pattern variable may not be declared where a variable of its
// name is in scope, whether a local or a pattern variable an earlier `if`
// introduced into the rest of the block.
class C {
    int afterPattern(Object o) {
        if (!(o instanceof String s)) return 0;
        if (o instanceof Integer s) return 1;
//~^ J05005 pattern-redeclares-variable-in-scope
        return 2;
    }

    int afterLocal(Object o) {
        String t = "";
        if (o instanceof String t) return 1;
//~^ J05005 pattern-redeclares-variable-in-scope
        return 2;
    }
}
