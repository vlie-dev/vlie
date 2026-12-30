//! verdict: javac 27.0.1.1 reject h=412c032018122b4d compiler.err.cant.apply.symbols(-,kindname.method)@14:9
class References {
    interface Sink<X> {
        void accept(X x);
    }

    void g(String s, Integer i) { }
    void g(Integer i, String s) { }

    void over(Sink<String> sink) { }
    void over(Runnable runnable) { }

    void test() {
        over(this::g);
        //~^ J11002 method-reference-arity
    }
}
