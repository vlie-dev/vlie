//! tests: J05011 operands-introduce-one-name
//! verdict: javac 27.0.1.1 reject h=488d548eb06c74f7 compiler.err.match.binding.exists@9:38 compiler.err.match.binding.exists@14:41 compiler.err.match.binding.exists@19:18 compiler.err.match.binding.exists@24:38
// JLS 6.3.1: two operands may not introduce a pattern variable of one name
// on the outcomes the rule pairs, even where neither sees the other's:
// both when true for `||`, both when false for `&&`, and the pairs of
// 6.3.1.4 for `?:`. javac reports it at the operator.
class C {
    boolean or(Object o, Object p) {
        return o instanceof String s || p instanceof String s;
//~^ J05011 operands-introduce-one-name
    }

    boolean and(Object o, Object p) {
        return !(o instanceof String s) && !(p instanceof String s);
//~^ J05011 operands-introduce-one-name
    }

    boolean branches(Object o, Object p, boolean b) {
        return b ? o instanceof String s : p instanceof String s;
//~^ J05011 operands-introduce-one-name
    }

    boolean conditionAndElse(Object o, Object p) {
        return o instanceof String s ? false : p instanceof String s;
//~^ J05011 operands-introduce-one-name
    }
}
