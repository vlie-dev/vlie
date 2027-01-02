//! tests: J05005 pattern-redeclares-variable-in-scope
//! tests: J05011 operand-redeclares-pattern-variable
//! verdict: javac 27.0.1.1 reject h=649b53c719801062 compiler.err.already.defined(-,kindname.variable)@7:40 compiler.err.match.binding.exists@12:62
class DollarPattern {
    boolean local(Object input) {
        int $value = 0;
        return input instanceof String $value;
//~^ J05005 pattern-redeclares-variable-in-scope
    }

    boolean patterns(Object a, Object b) {
        return a instanceof String $n && b instanceof String $n;
//~^ J05011 operand-redeclares-pattern-variable
    }
}
