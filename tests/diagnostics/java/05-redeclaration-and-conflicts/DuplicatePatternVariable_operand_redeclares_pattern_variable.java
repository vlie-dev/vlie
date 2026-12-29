//! tests: J05011 operand-redeclares-pattern-variable
//! verdict: javac 27.0.1.1 reject h=d0bdc2ebf6912c18 compiler.err.match.binding.exists@9:61 compiler.err.match.binding.exists@14:66 compiler.err.match.binding.exists@19:60 compiler.err.match.binding.exists@24:60 compiler.err.match.binding.exists@30:63
// JLS 6.3.1: an operand may not declare a pattern variable of the name of
// one an earlier operand puts in its scope, whether the right operand of
// `&&` or `||`, a branch of `?:`, or a branch or loop body that isn't a
// block.
class C {
    boolean and(Object o, Object p) {
        return o instanceof String s && p instanceof String s;
//~^ J05011 operand-redeclares-pattern-variable
    }

    boolean or(Object o, Object p) {
        return !(o instanceof String s) || !(p instanceof String s);
//~^ J05011 operand-redeclares-pattern-variable
    }

    boolean conditional(Object o, Object p) {
        return o instanceof String s ? p instanceof String s : false;
//~^ J05011 operand-redeclares-pattern-variable
    }

    int thenWithoutBlock(Object o, Object p) {
        if (o instanceof String s) if (p instanceof String s) return 1;
//~^ J05011 operand-redeclares-pattern-variable
        return 0;
    }

    int loopBodyWithoutBlock(Object o, Object p) {
        while (o instanceof String s) if (p instanceof String s) return 1;
//~^ J05011 operand-redeclares-pattern-variable
        return 0;
    }
}
