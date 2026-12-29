//! tests: J07012 qualifier-names-the-method-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9ae0e8b45f9df477
class Outer {
    void run(Outer this) { }

    class Inner {
        void run(Inner Inner.this) { }
        void stop(Inner Outer.Inner.this) { }
    }
}
