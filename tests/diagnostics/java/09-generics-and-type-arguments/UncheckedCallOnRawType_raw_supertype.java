//! tests: J09013 member-through-raw-supertype
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=c97da877e551866e compiler.warn.unchecked.call.mbr.of.raw.type@16:27 compiler.warn.unchecked.call.mbr.of.raw.type@25:26
interface Visitor<P, R> {
    default R visit(Object node, P data) {
        return null;
    }
}

abstract class BaseRule implements Visitor {
}

class Rule extends BaseRule {
    @Override
    public Object visit(Object node, Object data) {
        return super.visit(node, data);
        //~^ J09013 member-through-raw-supertype
    }

    Object again(Rule other, Object node) {
        return other.visit(node, null);
    }

    Object through(BaseRule base, Object node) {
        return base.visit(node, null);
        //~^ J09013 member-through-raw-supertype
    }
}
