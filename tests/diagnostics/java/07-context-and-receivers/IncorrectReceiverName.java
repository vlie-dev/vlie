//! verdict: javac 27.0.1.1 reject h=5edf7441ceebaf4a compiler.err.incorrect.receiver.name@4:29
class Outer {
    class Inner {
        void run(Inner Outer.this) { }
//~^ J07012 qualifier-names-another-class
    }
}
