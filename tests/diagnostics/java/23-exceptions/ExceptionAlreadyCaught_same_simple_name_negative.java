//! tests: J23004 unrelated-types
//! expect: none
//! varies: two member classes of one simple name
//! verdict: javac 27.0.1.1 accept h=a04055b1fc775701
class First {
    static class Ex extends Exception {}
}

class Second {
    static class Ex extends Exception {}
}

class Test {
    void work() throws First.Ex, Second.Ex {}

    void f() {
        try {
            work();
        } catch (First.Ex e) {
        } catch (Second.Ex e) {
        }
    }
}
