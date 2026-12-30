//! verdict: javac 27.0.1.1 reject h=7938f207369d0ee6 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:55
import java.util.EventListener;
import java.util.List;

class Probe {
    <T extends EventListener> void add(T t, List<? extends Runnable> tasks) {
        check(t.getClass());
        Class<? extends EventListener> listener = t.getClass();
        Class<? extends Runnable> task = tasks.get(0).getClass();
        Class<? extends String> unrelated = t.getClass();
//                                          ^ J08001 get-class-type-variable-erases-to-its-bound
    }

    void check(Class<? extends EventListener> listener) {}
}
