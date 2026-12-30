//! tests: J11006 anonymous-class-overrides-superclass-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=886753fd29efe5b5
class AnonOverrideSuper {
    static class Base {
        void run() {}
    }
    Base make() {
        return new Base() {
            @Override
            void run() {}
            void call() {
                run();
            }
        };
    }
}
