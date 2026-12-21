//! tests: J30001 use-inside-the-declaring-outermost-class
//! expect: none
//! verdict: javac 25.0.5 accept h=800c095d8e5ea20b
class Owner {
    @Deprecated(forRemoval = true)
    static void old() {}

    @Deprecated(forRemoval = true)
    static class Inner {}

    void run() {
        old();
        Inner inner = new Inner();
    }

    static class Nested {
        void run() {
            old();
        }
    }
}
