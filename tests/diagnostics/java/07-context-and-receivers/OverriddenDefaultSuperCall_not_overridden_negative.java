//! tests: J07019 method-not-overridden-elsewhere
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a47dec80d28d44d9
interface Base {
    default void run() { }
    default void stop() { }
}

interface Faster extends Base {
    default void run() { }
}

interface Plain extends Base { }

class Runner implements Faster, Plain {
    void go() {
        Plain.super.stop();
        Faster.super.run();
    }
}
