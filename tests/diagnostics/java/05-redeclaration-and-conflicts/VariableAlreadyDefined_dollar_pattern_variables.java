//! verdict: javac 27.0.1.1 reject h=9f728d43d9d9401e compiler.err.already.defined(-,kindname.variable)@6:40 compiler.err.match.binding.exists@9:62
//! tests: J05005 dollar-pattern-variables
class C {
    boolean afterLocal(Object value) {
        String $x = "";
        return value instanceof String $x; //~ J05005
    }
    boolean twoPatterns(Object a, Object b) {
        return a instanceof String $x && b instanceof String $x; //~ J05011 dollar-pattern-variables
    }
    boolean siblingBlocks(Object a, Object b) {
        if (a instanceof String $x) {}
        return b instanceof String $x;
    }
}
