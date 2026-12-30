//! tests: J10002 rejected-overload-recovery
//! verdict: javac 27.0.1.1 reject h=aee7788ee07c53a0 compiler.err.cant.apply.symbols(-,kindname.method)@30:16 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@31:34 compiler.err.cant.apply.symbols(-,kindname.method)@32:16
import java.util.List;
import java.util.Set;

class Library {
    <T> List<T> pick(List<T> values) {
        return values;
    }

    <T> Set<T> pick(Set<T> values) {
        return values;
    }

    <T> T one(T value) {
        return value;
    }

    private <T> T hidden(T value) {
        return value;
    }

    <T> List<T> hidden(List<T> values) {
        return values;
    }
}

class Use {
    void run(Library library) {
        library.pick("x"); //~ J11002 generic-receiver-rejection
        String text = library.one(1); //~ J10002 target-bounds-contradict-the-arguments
        library.hidden(1); //~ J11002 inaccessible-beside-inapplicable
    }
}
