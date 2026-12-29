//! tests: J08001 anonymous-class-of-enclosing-local-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=92ced1bcf8d112b1
// A local class is in scope in its own body (JLS 6.3), so an anonymous class
// a method of it creates extends it, and the creation is an instance of it.
abstract class Parent {
    abstract void run();
}

class Factory {
    Parent make() {
        int base = 10;
        class Task extends Parent {
            Task copy() {
                return new Task() {
                    private final int offset = base;

                    @Override
                    void run() {}
                };
            }

            @Override
            void run() {}
        }
        return new Task().copy();
    }
}
