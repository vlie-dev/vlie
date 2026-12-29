//! tests: J09012 super-call-in-generic-class
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=5e50ff528c7906ae compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@23:45
interface Expr<T> {
    Expr<T> copy();
}

interface SwitchExpr<T, S> extends Expr<T> {
    SwitchExpr<T, S> copy();
}

abstract class ExprImpl<T> implements Expr<T> {
    public Expr<T> copy() {
        return null;
    }
}

// Condition: `super.copy()` is `ExprImpl<T>`'s `Expr<T>`, with `T` the
// subclass's own, so the cast to `SwitchExpr<T, S>` leaves `S` unchecked
// (spoon's `CtSwitchExpressionImpl.clone`).
class SwitchImpl<T, S> extends ExprImpl<T> implements SwitchExpr<T, S> {
    public SwitchExpr<T, S> copy() {
        return (SwitchExpr<T, S>) super.copy();
        //~^ J09012 super-call-in-generic-class
    }
}

// Near miss: the cast's arguments follow from the operand's.
class Plain<T> extends ExprImpl<T> {
    public Expr<T> copy() {
        return (Expr<T>) super.copy();
    }
}
