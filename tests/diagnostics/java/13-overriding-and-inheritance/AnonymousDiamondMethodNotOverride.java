//! verdict: javac 27.0.1.1 reject h=56b194d9544f5bfd compiler.err.anonymous.diamond.method.does.not.override.superclass(compiler.misc.diamond.anonymous.methods.implicitly.override,-)@10:18
class Handlers {
    interface Handler<T> {
        void handle(T value);
    }

    void install() {
        Handler<String> handler = new Handler<>() {
            public void handle(String value) { }
            void log() { }
//~^ J13020 method-overrides-nothing
        };
    }
}
