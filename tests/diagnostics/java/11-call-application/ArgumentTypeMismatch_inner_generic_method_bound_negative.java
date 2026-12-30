//! tests: J11003 inner-generic-method-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6e6eaef019f5adfd
interface Tree {}

abstract class JTree implements Tree {}

abstract class Visitor {
    abstract <T extends JTree> T visit(T t);
}

class Use {
    static Tree negate(Tree tree) {
        return tree;
    }

    void m() {
        new Visitor() {
            @Override
            <T extends JTree> T visit(T t) {
                Tree negated = negate(t);
                @SuppressWarnings("unchecked")
                T cast = (T) negated;
                return cast;
            }
        };
        class Local extends Visitor {
            @Override
            <T extends JTree> T visit(T t) {
                Tree negated = negate(t);
                return t;
            }

            <U extends T, T extends Tree> Tree sibling(U u) {
                return negate(u);
            }
        }
    }
}
