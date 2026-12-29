//! tests: J05005 pattern-redeclares-pattern-variable-through-block
//! verdict: javac 27.0.1.1 reject h=c982313e8794d08e compiler.err.already.defined(-,kindname.variable)@11:37 compiler.err.already.defined(-,kindname.variable)@19:56 compiler.err.already.defined(-,kindname.variable)@27:60 compiler.err.already.defined(-,kindname.variable)@36:69
// JLS 6.4: a pattern variable declared inside a block, a lambda body or a
// `for` statement where a pattern variable of its name is in scope is
// javac's `already.defined`, not `match.binding.exists`.
import java.util.function.Predicate;

class C {
    int thenBlock(Object o, Object p) {
        if (o instanceof String s) {
            if (p instanceof String s) return 1;
//~^ J05005 pattern-redeclares-pattern-variable-through-block
        }
        return 0;
    }

    int ruleBlock(Object o, Object p) {
        return switch (o) {
            case String s -> { if (p instanceof String s) yield 1; yield 0; }
//~^ J05005 pattern-redeclares-pattern-variable-through-block
            default -> 0;
        };
    }

    int lambda(Object o) {
        if (o instanceof String s) {
            Predicate<Object> q = x -> x instanceof String s;
//~^ J05005 pattern-redeclares-pattern-variable-through-block
        }
        return 0;
    }

    int groupFor(Object o, Object p) {
        switch (o) {
            case String s:
                for (int k = 0; k < 1; k++) if (p instanceof String s) return 1;
//~^ J05005 pattern-redeclares-pattern-variable-through-block
                return 2;
            default:
                return 0;
        }
    }
}
