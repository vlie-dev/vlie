//! verdict: javac 27.0.1.1 reject h=e9f491408918369e compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:41
class Boxes {
    static class Labeled<T> {
        Labeled(T value, String label) {
        }
    }

    void make() {
        Labeled<?> l = new Labeled<>(1, 2);
        //~^ J11003 diamond-concrete-parameter
    }
}
