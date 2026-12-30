//! tests: J11006 concrete-superclass-overrides-interface-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f86304fb7a7ef481
import java.util.function.Consumer;

class ConcreteSuperclassOverridesInterfaceDefault {
    interface Expr {}

    abstract static class ToStringVisitor<T> {
        public void visit(T expr) {}
    }

    interface ExprVisitor {
        default void visit(Expr expr) {}
    }

    static class DirectVisitor extends ToStringVisitor<Expr> implements ExprVisitor {
        void run(Expr e) {
            visit(e);
            this.visit(e);
        }
    }

    abstract static class MidVisitor extends ToStringVisitor<Expr> {}

    static class DeepVisitor extends MidVisitor implements ExprVisitor {
        void run(Expr e) {
            visit(e);
        }
    }

    void use(DirectVisitor direct, DeepVisitor deep, Expr e) {
        direct.visit(e);
        deep.visit(e);
        Consumer<Expr> ref = direct::visit;
        Consumer<Expr> deepRef = deep::visit;
        ref.accept(e);
        deepRef.accept(e);
    }
}
