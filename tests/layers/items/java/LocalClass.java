class LocalClass {
    void sneakyThrow(Throwable t) throws Throwable {
        class Thrower {
            void go(Throwable x) throws Throwable { throw x; }
        }
        new Thrower().go(t);
    }

    int compute(int n) {
        class Adder {
            int add(int a, int b) { return a + b; }
        }
        return new Adder().add(n, n);
    }
}
