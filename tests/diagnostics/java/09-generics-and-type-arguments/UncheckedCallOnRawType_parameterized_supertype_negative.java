//! tests: J09013 member-through-parameterized-supertype
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=a700088eebcc20f0
interface Visitor<P, R> {
    default R visit(Object node, P data) {
        return null;
    }

    default void plain(Object node) {}
}

abstract class BaseRule implements Visitor<Object, Object> {
}

abstract class RawRule implements Visitor {
}

class Rule extends BaseRule {
    @Override
    public Object visit(Object node, Object data) {
        return super.visit(node, data);
    }

    void use(RawRule raw, Object node) {
        raw.plain(node);
    }
}
