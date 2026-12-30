//! tests: J23001 inner-class-member-throws-the-outer-variable
//! verdict: javac 27.0.1.1 reject h=acc6090094d03f1f compiler.err.unreported.exception.need.to.catch.or.throw@26:17 compiler.err.unreported.exception.need.to.catch.or.throw@27:18 compiler.err.unreported.exception.need.to.catch.or.throw@28:19 compiler.err.unreported.exception.need.to.catch.or.throw@44:16 compiler.err.unreported.exception.need.to.catch.or.throw@45:17
// ===== file: classpath/lib/lib/Task.java =====
package lib;

public class Task<X extends Exception> {
    public class Step {
        public void run() throws X { }
    }

    public class Typed<T> {
        public void run(T value) throws X { }

        public <S extends Comparable<? super T>> void sort(S value) throws X { }
    }
}
// ===== file: Use.java =====
// A member of an inner class throws what the enclosing type's argument gives
// the enclosing class's variable, whether or not the inner class declares
// type parameters of its own.
import java.io.IOException;
import lib.Task;

class Use {
    void checked(Task<IOException>.Step step, Task<IOException>.Typed<String> typed) {
        step.run(); //~ J23001
        typed.run("a"); //~ J23001
        typed.sort("a"); //~ J23001
    }

    static class Source<X extends Exception> {
        class Step<T> {
            Step() throws X { }

            void run(T value) throws X { }
        }

        class Next extends Step<String> {
            Next() throws X { }
        }
    }

    void source(Source<IOException> source, Source<IOException>.Next next) {
        source.new Step<String>(); //~ J23001
        next.run("a"); //~ J23001
        try {
            next.run("a");
        } catch (IOException e) {
        }
    }

    void unchecked(
            Task<IllegalStateException>.Step step, Task<IllegalStateException>.Typed<String> typed) {
        step.run();
        typed.run("a");
        typed.sort("a");
    }

    void uncheckedSource(Source<IllegalStateException>.Next next) {
        next.run("a");
    }

    void declared(Task<IOException>.Typed<String> typed) throws IOException {
        typed.run("a");
        typed.sort("a");
    }
}
