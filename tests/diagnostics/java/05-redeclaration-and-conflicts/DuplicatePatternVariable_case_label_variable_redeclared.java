//! tests: J05011 case-label-variable-redeclared
//! verdict: javac 27.0.1.1 reject h=07507885dfb7e865 compiler.err.match.binding.exists@12:41 compiler.err.match.binding.exists@22:52 compiler.err.match.binding.exists@30:50
// JLS 6.3.3: a case label's pattern variables are in scope in its guard and
// in its rule's body or its group's statements, and a pattern variable of
// the same name declared there, outside any block, is javac's
// `match.binding.exists`.
class C {
    int group(Object o, Object p) {
        switch (o) {
            case String s:
                int k = 0;
                if (p instanceof String s) return k;
//~^ J05011 case-label-variable-redeclared
                return 1;
            default:
                return 0;
        }
    }

    int guard(Object o, Object p) {
        return switch (o) {
            case String s when p instanceof String s -> 1;
//~^ J05011 case-label-variable-redeclared
            default -> 0;
        };
    }

    int ruleExpression(Object o, Object p) {
        return switch (o) {
            case String s -> p instanceof String s ? 1 : 0;
//~^ J05011 case-label-variable-redeclared
            default -> 0;
        };
    }
}
