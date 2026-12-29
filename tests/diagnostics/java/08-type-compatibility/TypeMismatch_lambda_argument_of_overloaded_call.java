//! tests: J08001 lambda-argument-of-overloaded-call
//! verdict: javac 27.0.1.1 reject h=315fd44548c1015e compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@43:45 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@45:49 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@47:42 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@49:38 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@51:47 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@53:42
// A lambda argument with no target while overload resolution runs, because
// the candidates disagree at its position or it is a variable-arity
// argument, is attributed against the method or constructor selected, so a
// mismatch in its body is reported.
import java.util.function.Consumer;

class Overloads {
    interface Step { void run(String r) throws Throwable; }

    interface Step2<T extends java.io.Serializable> { T run(String r) throws Throwable; }

    static class Varargs { void then(Step... steps) { } }

    static class Disagreeing {
        void then(Step step) { }

        <T extends java.io.Serializable> T then(Step2<T> step) { return null; }
    }

    static class Both {
        void then(Step... steps) { }

        <T extends java.io.Serializable> T then(Step2<T> step) { return null; }
    }

    static class Box<T> {
        Box(Consumer<T> c) { }

        Box(String name) { }
    }

    static class Task {
        Task(Runnable r) { }

        Task(String name) { }

        Task(Runnable... rs) { }
    }

    void m() {
        new Varargs().then(r -> { int bad = r; });
//                                          ^ J08001 lambda-argument-of-overloaded-call
        new Disagreeing().then(r -> { int bad = r; });
//                                              ^ J08001 lambda-argument-of-overloaded-call
        new Both().then(r -> { int bad = r; });
//                                       ^ J08001 lambda-argument-of-overloaded-call
        new Thread(() -> { int bad = "s"; });
//                                   ^ J08001 lambda-argument-of-overloaded-call
        new Task(() -> { }, () -> { int bad = "s"; });
//                                            ^ J08001 lambda-argument-of-overloaded-call
        new Box<String>(x -> { int bad = x; });
//                                       ^ J08001 lambda-argument-of-overloaded-call
    }
}
