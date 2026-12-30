//! tests: J11002 lambda-arity-raw-diagnostics
//! options: -XDrawDiagnostics
//! verdict: javac 27.0.1.1 reject h=c1b855525254fbf3 compiler.err.cant.apply.symbols(-,kindname.method)@12:9
class Tasks {
    static void pick(Runnable task) {
    }

    static void pick(Runnable task, int times) {
    }

    void use() {
        pick(x -> x);
//      ^ J11002 lambda-arity-raw-diagnostics
    }
}
