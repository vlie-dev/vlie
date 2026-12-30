//! tests: J05005 for-each-variable-redeclares-pattern-variable
//! verdict: javac 27.0.1.1 reject h=709c81af425bc239 compiler.err.already.defined(-,kindname.variable)@11:25 compiler.err.already.defined(-,kindname.variable)@21:21
// JLS 6.4: an enhanced `for` variable may not be declared where a pattern
// variable of its name is in scope, inside the branch that sees it or after
// an `if` that introduces it into the rest of the block.
import java.util.List;

class C {
    int inThen(Object o, List<String> names) {
        if (o instanceof String s) {
            for (String s : names) {
//~^ J05005 for-each-variable-redeclares-pattern-variable
                return s.length();
            }
        }
        return 0;
    }

    int afterIf(Object o, List<String> names) {
        if (!(o instanceof String s)) return 0;
        for (String s : names) {
//~^ J05005 for-each-variable-redeclares-pattern-variable
            return s.length();
        }
        return 0;
    }
}
