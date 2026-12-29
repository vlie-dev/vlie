//! from: reactor-core/AutomaticContextPropagationTest.java
//! tests: J11006 captured-void-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ba7f7e9b601568d2
import java.util.concurrent.ExecutorService;
import java.util.function.Function;

class CapturedVoidReference {
    interface Listener<T> { void done(); }
    <T> void install(Function<Listener<? super T>, Listener<T>> fn) {}

    void run(ExecutorService pool) {
        this.<String>install(listener -> new Listener<String>() {
            public void done() { pool.submit(listener::done); }
        });
    }
}
