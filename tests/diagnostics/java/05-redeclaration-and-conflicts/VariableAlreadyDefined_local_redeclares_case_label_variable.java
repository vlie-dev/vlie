//! tests: J05005 local-redeclares-case-label-variable
//! verdict: javac 27.0.1.1 reject h=c68cd9b639dd0dd5 compiler.err.already.defined(-,kindname.variable)@9:24 compiler.err.already.defined(-,kindname.variable)@20:24
// JLS 6.3.3, 6.4: a local may not be declared in a case's group or rule
// block where the case label's pattern variable of its name is in scope.
class C {
    int group(Object o) {
        switch (o) {
            case String s:
                String s = "";
//~^ J05005 local-redeclares-case-label-variable
                return 1;
            default:
                return 0;
        }
    }

    int ruleBlock(Object o) {
        return switch (o) {
            case String s -> {
                String s = "";
//~^ J05005 local-redeclares-case-label-variable
                yield 1;
            }
            default -> 0;
        };
    }
}
