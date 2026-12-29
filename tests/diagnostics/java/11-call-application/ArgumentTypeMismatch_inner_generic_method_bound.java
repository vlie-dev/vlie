//! tests: J11003 inner-generic-method-bound
//! verdict: javac 27.0.1.1 reject h=b830893be5c872db compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:22
abstract class Visitor {
    abstract <T extends Number> T visit(T t);
}

class Use {
    static void text(String s) {}

    void m() {
        new Visitor() {
            @Override
            <T extends Number> T visit(T t) {
                text(t);
//                   ^ J11003 inner-generic-method-bound
                return t;
            }
        };
        class Local extends Visitor {
            @Override
            <T extends Number> T visit(T t) {
                text(t);
//                   ^ J11003 inner-generic-method-bound
                return t;
            }
        }
    }
}
