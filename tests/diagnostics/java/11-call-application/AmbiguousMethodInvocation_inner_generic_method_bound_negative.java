//! tests: J11006 inner-generic-method-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9c34ec9c396dc752
import java.util.List;

interface Tree {}

abstract class JTree implements Tree {}

class Copier<P> {
    public <T extends Tree> T copy(T tree, P p) {
        return tree;
    }

    public <T extends Tree> List<T> copy(List<T> trees, P p) {
        return trees;
    }
}

class Use {
    void m() {
        new Copier<Void>() {
            @Override
            public <T extends Tree> T copy(T tree, Void v) {
                if (tree instanceof JTree) {
                    return super.copy(tree, null);
                }
                return tree;
            }
        };
        class Local extends Copier<Void> {
            @Override
            public <T extends Tree> T copy(T tree, Void v) {
                return super.copy(tree, null);
            }
        }
    }
}
