//! tests: J13020 private-or-explicit-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d0ab9d9176cf25dd
class Handlers {
    interface Handler<T> {
        void handle(T value);
    }

    void install() {
        Handler<String> first = new Handler<>() {
            public void handle(String value) { log(); }
            private void log() { }
            public String toString() { return "first"; }
        };
        Handler<String> second = new Handler<String>() {
            public void handle(String value) { }
            void log() { }
        };
    }
}
