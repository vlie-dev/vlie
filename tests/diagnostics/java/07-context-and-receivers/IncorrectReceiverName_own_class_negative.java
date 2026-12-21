//! tests: J07012 qualifier-names-the-method-class
//! expect: none
//! verdict: javac 25.0.5 accept h=9ae0e8b45f9df477
class Outer {
    void run(Outer this) { }

    class Inner {
        void run(Inner Inner.this) { }
        void stop(Inner Outer.Inner.this) { }
    }
}
